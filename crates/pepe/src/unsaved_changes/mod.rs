//! Закрытие окна и вкладок и смена проекта, когда есть несохранённые правки.

pub mod msg;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use pepe_lib::{files::untitled::is_untitled, infra::util::name};
use pepe_ui::{
    draw::parts::Tone,
    text::{Phrase, UiText, shown, t},
};

use crate::{
    disk::{msg::DiskEvent, view::PendingWrite},
    exec::{
        AfterExit, Component, ComponentId, ComputeView, Cx, Event, ExecEvent, QuestionId, Reply,
        Responder, Service, TrackedMap, TrackingReader, ViewId, ViewTypeId, views_from_state,
        work::RequestSlot,
    },
    popup::{
        Popup,
        msg::{CheckLabel, PopupAnswer, PopupQuestion, PopupRequest, QuestionOption},
    },
    session::msg::SessionMsg,
    status::view::{StandingNotice, StandingNoticeView, StandingRank},
    texts::{msg::TextsMsg, view::Text},
    vcs::{
        msg::VcsMsg,
        view::{RunningGitWrite, RunningGitWriteView},
    },
};
use msg::{CanSwitchProject, UnsavedChangesMsg};

/// Чего ждёт закрытие окна.
enum ExitWait {
    /// Конца идущей записи; после неё закрытие начинается заново.
    WritesEnd(AfterExit),
    /// Записи файлов, о которых ответили "Сохранить".
    Confirmed(AfterExit, FileRevisions),
    /// Конца команды git: прерванная, она оставила бы рабочую копию недописанной.
    GitEnd(AfterExit),
}

/// Файлы и ревизия каждого, о которой спрашивали или ответили: по ней находится переименованный
/// файл.
type FileRevisions = BTreeMap<PathBuf, u64>;

#[derive(Default)]
pub struct UnsavedChanges {
    exit_wait: TrackedMap<ExitWait>,
    /// Вкладки, которые закроются после записи.
    files_to_close: FileRevisions,
    /// Вкладки, которые закроются без записи, когда закроются все вкладки `files_to_close`: отказ
    /// записать один файл оставляет и их.
    files_to_discard: FileRevisions,
    /// Те из `files_to_close`, чья следующая ревизия - от форматирования.
    reformatted: BTreeSet<PathBuf>,
    unsaved_question: Option<UnsavedQuestion>,
    project_switch: Option<ProjectSwitch>,
    /// Вопрос о правках, заданный при смене проекта.
    switch_question: Option<UnsavedQuestion>,
}

/// Смена проекта, которая ждёт ответа: кому ответить и записи каких файлов дождаться, если выбрано
/// "Сохранить".
struct ProjectSwitch {
    responder: Responder<UnsavedChanges>,
    files_to_save: Option<FileRevisions>,
}

views_from_state! { UnsavedChanges {
    exit_wait: ExitWait[id: ()] => { StandingNotice(ComponentId::UnsavedChanges) }
} }

impl ComputeView<StandingNotice> for ExitWait {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> StandingNoticeView {
        let text = match self {
            ExitWait::WritesEnd(_) | ExitWait::Confirmed(..) => UiText::WindowClosesAfterSave,
            ExitWait::GitEnd(_) => UiText::WindowClosesAfterGit,
        };

        StandingNoticeView {
            rank: StandingRank::AboveNotices,
            tone: Tone::Plain,
            text: text.into(),
        }
    }
}

const UNSAVED_QUESTION: RequestSlot = RequestSlot::new("unsaved");
const SWITCH_PROJECT: RequestSlot = RequestSlot::new("leave");

/// Кнопки вопроса. Надпись на "Сохранить" составляет окошко: она зависит от числа отмеченных
/// файлов.
const DISCARD_BUTTON: usize = 0;
const CANCEL_BUTTON: usize = 1;
const SAVE_BUTTON: usize = 2;

/// Файлы по порядку строк вопроса: безымянные - последними.
fn rows_of(files: &FileRevisions) -> Vec<(&PathBuf, u64)> {
    let mut rows: Vec<_> = files
        .iter()
        .map(|(path, revision)| (path, *revision))
        .collect();
    rows.sort_by_key(|(path, _)| is_untitled(path));

    rows
}

/// Вопрос о безымянном тексте `path`, вкладку которого закрывают одну.
fn untitled_request(path: &Path, line_count: usize) -> PopupRequest {
    let title = Phrase::SaveUntitledQuestion(shown(name(path))).to_string();
    let text = Phrase::UntitledWillBeLost { lines: line_count }.to_string();

    PopupRequest::Question(PopupQuestion {
        title,
        text,
        options: vec![
            QuestionOption::danger(t(UiText::DontSave)),
            QuestionOption::new(t(UiText::KeepOpen)),
            QuestionOption::new(t(UiText::SaveAsDots)),
        ],
        primary: SAVE_BUTTON,
        cancel: Some(CANCEL_BUTTON),
        ..PopupQuestion::default()
    })
}

/// Вопрос о правках в `files` перед закрытием окна (`is_exit`) или вкладок; `asides` - сколько
/// правок в каждом.
fn unsaved_request(is_exit: bool, files: &FileRevisions, asides: Vec<String>) -> PopupRequest {
    let title = match is_exit {
        true => UiText::SaveBeforeQuit,
        false => UiText::SaveBeforeClose,
    };
    PopupRequest::Question(PopupQuestion {
        title: t(title).into(),
        text: t(UiText::UnsavedWillBeLost).into(),
        checks: (rows_of(files).into_iter())
            .map(|(path, _)| (CheckLabel::File(path.clone()), true))
            .collect(),
        check_asides: asides,
        options: vec![
            QuestionOption::danger(t(UiText::DontSave)),
            QuestionOption::new(t(UiText::KeepOpen)),
            QuestionOption::new(""),
        ],
        primary: SAVE_BUTTON,
        cancel: Some(CANCEL_BUTTON),
        save: Some((SAVE_BUTTON, is_exit)),
        ..PopupQuestion::default()
    })
}

/// Вопрос о файлах `paths` для сценариев: вид окошка сверяется с настоящим.
#[cfg(test)]
pub(crate) fn question_about(is_exit: bool, rows: Vec<(PathBuf, String)>) -> PopupQuestion {
    let (paths, asides): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
    let files = paths.into_iter().zip(0..).collect();
    let PopupRequest::Question(question) = unsaved_request(is_exit, &files, asides) else {
        unreachable!("о правках спрашивает окошко");
    };

    question
}

/// Заданный вопрос о несохранённых файлах.
struct UnsavedQuestion {
    files: FileRevisions,
    /// Ревизии файлов по порядку строк вопроса: по ним флажок находит свой файл и после
    /// переименования.
    rows: Vec<u64>,
}

impl UnsavedQuestion {
    /// Делит файлы на отмеченные и остальные. В вопросе об одном безымянном тексте флажков нет, и
    /// отмечен он сам.
    fn split_by_checks(self, checks: &[bool]) -> (Vec<PathBuf>, Vec<PathBuf>) {
        if checks.is_empty() {
            return (self.files.into_keys().collect(), Vec::new());
        }
        let is_checked = |revision: &u64| {
            self.rows
                .iter()
                .zip(checks)
                .any(|(row_revision, &is_row_checked)| is_row_checked && row_revision == revision)
        };
        let (checked_files, unchecked_files): (FileRevisions, FileRevisions) = self
            .files
            .into_iter()
            .partition(|(_, revision)| is_checked(revision));

        (
            checked_files.into_keys().collect(),
            unchecked_files.into_keys().collect(),
        )
    }
}

/// Сколько правок в тексте `path`, а у безымянного - сколько строк.
fn aside(path: &PathBuf, cx: &Cx<UnsavedChanges>) -> String {
    let Some(text) = cx.read::<Text>(path) else {
        return String::new();
    };
    if is_untitled(path) {
        return Phrase::LineCount(text.snapshot.line_count()).to_string();
    }
    let edits = text.unsaved_edits.filter(|count| *count > 0);

    edits.map_or(String::new(), |count| Phrase::EditCount(count).to_string())
}

/// Сведения о каждом файле вопроса по порядку его строк.
fn asides(files: &FileRevisions, cx: &Cx<UnsavedChanges>) -> Vec<String> {
    let rows = rows_of(files).into_iter();

    rows.map(|(path, _)| aside(path, cx)).collect()
}

fn is_dirty(path: &PathBuf, cx: &Cx<UnsavedChanges>) -> bool {
    cx.read::<Text>(path).is_some_and(|text| text.is_dirty)
}

/// Записано ли на диск нынешнее состояние текста, и не идёт ли запись.
fn is_written(path: &PathBuf, cx: &Cx<UnsavedChanges>) -> bool {
    !is_dirty(path, cx) && cx.read::<PendingWrite>(path).is_none()
}

fn text_revision(path: &PathBuf, cx: &Cx<UnsavedChanges>) -> Option<u64> {
    cx.read::<Text>(path).map(|text| text.revision())
}

/// Обновляет пути после переименований; закрытые файлы из списка пропадают.
fn update_paths(files: FileRevisions, cx: &Cx<UnsavedChanges>) -> FileRevisions {
    let find_current = |(path, revision): (PathBuf, u64)| {
        let find_moved = || {
            cx.ids::<Text>()
                .find(|path| text_revision(path, cx) == Some(revision))
        };
        let current_path = match text_revision(&path, cx) {
            Some(_) => Some(path),
            None => find_moved().cloned(),
        };

        current_path.map(|path| (path, revision))
    };

    files.into_iter().filter_map(find_current).collect()
}

impl UnsavedChanges {
    /// Закрывает окно, а затем делает `after_exit`. Если идёт запись, ждёт её конца; если есть
    /// правки, спрашивает о них. `after_exit` едет в самих сообщениях: с отменённым закрытием
    /// пропадает и оно.
    fn quit(&mut self, after_exit: AfterExit, cx: &mut Cx<Self>) {
        if cx.ids::<PendingWrite>().next().is_some() {
            self.exit_wait
                .insert((), ExitWait::WritesEnd(after_exit), cx);
            return;
        }
        let unsaved_paths = cx.ids::<Text>().filter(|path| is_dirty(path, cx));
        let unsaved_paths: Vec<PathBuf> = unsaved_paths.cloned().collect();
        if unsaved_paths.is_empty() {
            return self.exit(after_exit, cx);
        }
        let request = self.prepare_question(true, unsaved_paths, cx);
        cx.ask::<Popup>(request, UNSAVED_QUESTION, move |reply| {
            UnsavedChangesMsg::QuitAnswered(after_exit, reply)
        });
    }

    /// Правок больше нет: закрывает окно, а если git меняет репозиторий, ждёт его. Загрузку ждать
    /// незачем, она прерывается.
    fn exit(&mut self, after_exit: AfterExit, cx: &mut Cx<Self>) {
        let git_write = cx.read::<RunningGitWrite>(&ComponentId::Vcs).copied();
        let Some(RunningGitWriteView { can_stop }) = git_write else {
            return cx.send(SessionMsg::Exit(after_exit));
        };
        self.exit_wait.insert((), ExitWait::GitEnd(after_exit), cx);
        if can_stop {
            cx.send(VcsMsg::StopWrite);
        }
    }

    /// Очередь git пошла дальше: закрытие, которое её ждало, продолжается.
    fn git_write_changed(&mut self, cx: &mut Cx<Self>) {
        if let Some(&ExitWait::GitEnd(after_exit)) = self.exit_wait.get(&()) {
            self.exit_wait.remove(&(), cx);
            self.exit(after_exit, cx);
        }
    }

    /// Закрывает тексты с правками. Если нынешнее состояние уже пишется, вкладка закроется после
    /// записи; об остальных спрашивает.
    fn close(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        let is_being_written =
            |path: &PathBuf| cx.read::<PendingWrite>(path).copied() == text_revision(path, cx);
        let (written_paths, unsaved_paths): (Vec<_>, Vec<_>) =
            paths.into_iter().partition(is_being_written);
        self.close_written(written_paths, cx);
        if unsaved_paths.is_empty() {
            return;
        }
        let request = self.prepare_question(false, unsaved_paths, cx);
        cx.ask::<Popup>(request, UNSAVED_QUESTION, UnsavedChangesMsg::CloseAnswered);
    }

    /// Запоминает вопрос о файлах `paths` и возвращает его для окошка.
    fn prepare_question(
        &mut self,
        is_exit: bool,
        paths: Vec<PathBuf>,
        cx: &Cx<Self>,
    ) -> PopupRequest {
        let files = Self::file_revisions(paths, cx);
        let only_path = files.keys().next().filter(|_| files.len() == 1 && !is_exit);
        let only_untitled = only_path.filter(|path| is_untitled(path));
        let request = match only_untitled.and_then(|path| Some((path, cx.read::<Text>(path)?))) {
            Some((path, text)) => untitled_request(path, text.snapshot.line_count()),
            None => {
                let asides = asides(&files, cx);

                unsaved_request(is_exit, &files, asides)
            }
        };
        let rows = rows_of(&files).into_iter().map(|(_, revision)| revision);
        let rows = rows.collect();
        self.unsaved_question = Some(UnsavedQuestion { files, rows });

        request
    }

    fn file_revisions(paths: Vec<PathBuf>, cx: &Cx<Self>) -> FileRevisions {
        let with_revision =
            |path: PathBuf| text_revision(&path, cx).map(|revision| (path, revision));

        paths.into_iter().filter_map(with_revision).collect()
    }

    /// Просьба сменить проект. Без правок ответ приходит сразу, с правками - после вопроса.
    /// Просьба, на которую ещё не ответили, получает отказ.
    fn switch_project(&mut self, responder: Responder<UnsavedChanges>, cx: &mut Cx<Self>) {
        self.answer_switch(false, cx);
        let unsaved_paths = cx.ids::<Text>().filter(|path| is_dirty(path, cx));
        let unsaved_paths: Vec<PathBuf> = unsaved_paths.cloned().collect();
        if unsaved_paths.is_empty() {
            return cx.answer(responder, Reply::Answered(true));
        }
        let files = Self::file_revisions(unsaved_paths, cx);
        let asides = asides(&files, cx);
        let request = unsaved_request(false, &files, asides);
        let rows = rows_of(&files).into_iter().map(|(_, revision)| revision);
        let rows = rows.collect();
        self.switch_question = Some(UnsavedQuestion { files, rows });
        self.project_switch = Some(ProjectSwitch {
            responder,
            files_to_save: None,
        });
        cx.ask::<Popup>(request, SWITCH_PROJECT, UnsavedChangesMsg::SwitchAnswered);
    }

    /// Отвечает на просьбу сменить проект и отменяет вопрос о правках, если он ещё открыт.
    fn answer_switch(&mut self, is_allowed: bool, cx: &mut Cx<Self>) {
        if self.switch_question.take().is_some() {
            cx.cancel(SWITCH_PROJECT);
        }
        if let Some(ProjectSwitch { responder, .. }) = self.project_switch.take() {
            cx.answer(responder, Reply::Answered(is_allowed));
        }
    }

    /// Отказывает в смене проекта, если она ждала записи.
    fn cancel_waiting_switch(&mut self, cx: &mut Cx<Self>) {
        if self
            .project_switch
            .as_ref()
            .is_some_and(|it| it.files_to_save.is_some())
        {
            self.answer_switch(false, cx);
        }
    }

    /// Закроет вкладки `paths`, когда их нынешнее состояние будет записано.
    fn close_written(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        self.files_to_close.extend(Self::file_revisions(paths, cx));
        self.complete_pending(cx);
    }

    /// Доводит до конца всё, что ждало записи. Окно закрывается, проект меняется и вкладки
    /// закрываются, когда записаны все файлы, о которых ответили "Сохранить"; вкладка, которую с
    /// тех пор правили, остаётся. Вопрос отменяется, если всё, о чём он спрашивает, уже записано
    /// или закрыто; файл, перечитанный с диска, вопроса не отменяет.
    fn complete_pending(&mut self, cx: &mut Cx<Self>) {
        let is_confirmed = matches!(self.exit_wait.get(&()), Some(ExitWait::Confirmed(..)));
        if is_confirmed
            && let Some(ExitWait::Confirmed(after_exit, files)) = self.exit_wait.get_mut(&(), cx)
        {
            let after_exit = *after_exit;
            *files = update_paths(std::mem::take(files), cx);
            if files.keys().all(|path| is_written(path, cx)) {
                self.exit_wait.remove(&(), cx);
                self.exit(after_exit, cx);
            }
        }
        if let Some(ProjectSwitch {
            files_to_save: Some(files),
            ..
        }) = &mut self.project_switch
        {
            *files = update_paths(std::mem::take(files), cx);
            if files.keys().all(|path| is_written(path, cx)) {
                self.answer_switch(true, cx);
            }
        }
        if let Some(UnsavedQuestion { files, .. }) = &mut self.switch_question {
            *files = update_paths(std::mem::take(files), cx);
            if files.keys().all(|path| !is_dirty(path, cx)) {
                self.answer_switch(true, cx);
            }
        }
        self.files_to_close = update_paths(std::mem::take(&mut self.files_to_close), cx);
        for (path, revision) in &mut self.files_to_close {
            let current = text_revision(path, cx).unwrap_or(*revision);
            if current != *revision && self.reformatted.remove(path) {
                *revision = current;
            }
        }
        self.files_to_close
            .retain(|path, revision| text_revision(path, cx) == Some(*revision));
        (self.reformatted).retain(|path| self.files_to_close.contains_key(path));
        let written_files = self
            .files_to_close
            .extract_if(.., |path, _| is_written(path, cx));
        let mut paths: Vec<PathBuf> = written_files.map(|(path, _)| path).collect();
        if self.files_to_close.is_empty() {
            let files = update_paths(std::mem::take(&mut self.files_to_discard), cx);
            let is_same =
                |(path, revision): &(PathBuf, u64)| text_revision(path, cx) == Some(*revision);
            paths.extend(files.into_iter().filter(is_same).map(|(path, _)| path));
        }
        if !paths.is_empty() {
            cx.send(TextsMsg::CloseDiscarding { paths });
        }
        let Some(UnsavedQuestion { files, .. }) = &mut self.unsaved_question else {
            return;
        };
        *files = update_paths(std::mem::take(files), cx);
        let is_same_revision = |path, revision: &u64| text_revision(path, cx) == Some(*revision);
        if files
            .iter()
            .all(|(path, revision)| is_same_revision(path, revision) && !is_dirty(path, cx))
        {
            self.unsaved_question = None;
            cx.cancel(UNSAVED_QUESTION);
        }
    }
}

impl Component for UnsavedChanges {
    const ID: ComponentId = ComponentId::UnsavedChanges;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Text,
        ViewTypeId::PendingWrite,
        ViewTypeId::RunningGitWrite,
    ];
    type Msg = UnsavedChangesMsg;
    type Event = crate::exec::Never;

    /// Окно, вкладки и проект закрываются, только если пользователь выбрал ответ. Отменённый вопрос
    /// и паника в окошке значат отказ.
    fn handle(&mut self, msg: UnsavedChangesMsg, cx: &mut Cx<Self>) {
        match msg {
            UnsavedChangesMsg::Quit(after_exit) => self.quit(after_exit, cx),
            UnsavedChangesMsg::Close(paths) => self.close(paths, cx),
            UnsavedChangesMsg::Reformatting(path) => {
                if self.files_to_close.contains_key(&path) {
                    self.reformatted.insert(path);
                }
            }
            UnsavedChangesMsg::QuitAnswered(after_exit, answer) => {
                let Some(question) = self.unsaved_question.take() else {
                    return;
                };
                match answer {
                    Reply::Answered(PopupAnswer::Button {
                        option: SAVE_BUTTON,
                        checks,
                    }) => {
                        let (paths, _) = question.split_by_checks(&checks);
                        let exit_wait = ExitWait::Confirmed(
                            after_exit,
                            Self::file_revisions(paths.clone(), cx),
                        );
                        self.exit_wait.insert((), exit_wait, cx);
                        cx.send(TextsMsg::SaveAnswered(paths));
                        self.complete_pending(cx);
                    }
                    Reply::Answered(PopupAnswer::Button {
                        option: DISCARD_BUTTON,
                        ..
                    }) => self.exit(after_exit, cx),
                    _ => {}
                }
            }
            UnsavedChangesMsg::SwitchProject(responder) => self.switch_project(responder, cx),
            UnsavedChangesMsg::SwitchAnswered(answer) => {
                let Some(question) = self.switch_question.take() else {
                    return;
                };
                match answer {
                    Reply::Answered(PopupAnswer::Button {
                        option: SAVE_BUTTON,
                        checks,
                    }) => {
                        let (paths, _) = question.split_by_checks(&checks);
                        if let Some(project_switch) = &mut self.project_switch {
                            project_switch.files_to_save =
                                Some(Self::file_revisions(paths.clone(), cx));
                        }
                        cx.send(TextsMsg::SaveAnswered(paths));
                        self.complete_pending(cx);
                    }
                    Reply::Answered(PopupAnswer::Button {
                        option: DISCARD_BUTTON,
                        ..
                    }) => self.answer_switch(true, cx),
                    _ => self.answer_switch(false, cx),
                }
            }
            UnsavedChangesMsg::Withdrawn(id) => {
                if self
                    .project_switch
                    .as_ref()
                    .is_some_and(|it| it.responder.id() == id)
                {
                    self.project_switch = None;
                    self.answer_switch(false, cx);
                }
            }
            UnsavedChangesMsg::CloseAnswered(answer) => {
                let Some(question) = self.unsaved_question.take() else {
                    return;
                };
                match answer {
                    Reply::Answered(PopupAnswer::Button {
                        option: SAVE_BUTTON,
                        checks,
                    }) => {
                        let (paths_to_save, paths) = question.split_by_checks(&checks);
                        (self.files_to_discard).extend(Self::file_revisions(paths, cx));
                        cx.send(TextsMsg::SaveAnswered(paths_to_save.clone()));
                        self.close_written(paths_to_save, cx);
                    }
                    Reply::Answered(PopupAnswer::Button {
                        option: DISCARD_BUTTON,
                        ..
                    }) => {
                        let paths = question.files.into_keys().collect();
                        cx.send(TextsMsg::CloseDiscarding { paths });
                    }
                    _ => {}
                }
            }
        }
    }

    /// Любое действие пользователя отменяет отложенное закрытие окна и смену проекта, как и неудачная
    /// запись. Она же отменяет закрытие вкладки своего файла, а отказ в окне сохранения и паника в
    /// `Disk` или `Texts` - закрытие всех вкладок.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::UserInput(_)) => {
                self.exit_wait.remove(&(), cx);
                self.cancel_waiting_switch(cx);
            }
            Event::Exec(ExecEvent::ComponentPanicked(ComponentId::Disk | ComponentId::Texts))
            | Event::Disk(DiskEvent::SaveAsCancelled) => {
                self.exit_wait.remove(&(), cx);
                self.files_to_close.clear();
                self.files_to_discard.clear();
                self.cancel_waiting_switch(cx);
            }
            Event::Disk(DiskEvent::Written {
                path,
                failure: Some(_),
            }) => {
                self.exit_wait.remove(&(), cx);
                if self.files_to_close.remove(path).is_some() {
                    self.files_to_discard.clear();
                }
                self.cancel_waiting_switch(cx);
            }
            Event::Disk(DiskEvent::Written { failure: None, .. }) => {
                if let Some(&ExitWait::WritesEnd(after_exit)) = self.exit_wait.get(&())
                    && cx.ids::<PendingWrite>().next().is_none()
                {
                    self.exit_wait.remove(&(), cx);
                    self.quit(after_exit, cx);
                }
            }
            _ => {}
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        if matches!(view_id, ViewId::RunningGitWrite(_)) {
            return self.git_write_changed(cx);
        }
        self.complete_pending(cx);
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = UnsavedChanges::default();
    }
}

/// Кто меняет проект, спрашивает `UnsavedChanges`, чтобы правки не пропали молча.
impl Service for UnsavedChanges {
    type Question = CanSwitchProject;
    type Reply = bool;

    fn question_msg(
        _: CanSwitchProject,
        responder: Responder<UnsavedChanges>,
    ) -> UnsavedChangesMsg {
        UnsavedChangesMsg::SwitchProject(responder)
    }

    fn withdrawn_msg(id: QuestionId) -> UnsavedChangesMsg {
        UnsavedChangesMsg::Withdrawn(id)
    }
}
