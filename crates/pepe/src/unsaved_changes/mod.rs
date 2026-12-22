//! Закрытие окна и вкладок с несохранёнными правками.

pub mod msg;
pub mod view;

use std::{collections::BTreeMap, path::PathBuf};

use pepe_ui::text::{UiText, t};

use crate::session::msg::SessionMsg;
use crate::{
    disk::{msg::DiskEvent, view::PendingWrite},
    exec::{
        Component, ComponentId, ComputeView, Cx, Event, ExecEvent, QuestionId, Reply, Responder,
        Service, TrackedMap, TrackingReader, ViewId, ViewTypeId, views_from_state,
        work::RequestSlot,
    },
    popup::{
        Popup,
        msg::{PopupAnswer, PopupQuestion, PopupRequest, QuestionOption},
    },
    texts::{msg::TextsMsg, view::Text},
};
use msg::{CanSwitchProject, UnsavedChangesMsg};
use view::ExitPending;

/// Чего ждёт закрытие окна.
enum ExitWait {
    /// Конца записи: проверки заново.
    WritesEnd,
    /// Записи файлов, о которых ответили "Сохранить".
    Confirmed(FileRevisions),
}

/// Файлы и ревизия текста каждого, о которой ответили: по ней узнаётся переименованный.
type FileRevisions = BTreeMap<PathBuf, u64>;

#[derive(Default)]
pub struct UnsavedChanges {
    exit_wait: TrackedMap<ExitWait>,
    /// Вкладки, которые закроются после записи.
    closing: FileRevisions,
    open_question: Option<UnsavedQuestion>,
    /// Смена проекта ждёт ответа.
    project_switch: Option<ProjectSwitch>,
    /// Вопрос о правках при смене проекта.
    switch_question: Option<UnsavedQuestion>,
}

/// Кто спросил о смене проекта и записи каких файлов она ждёт после "Сохранить".
struct ProjectSwitch {
    responder: Responder<UnsavedChanges>,
    files_to_save: Option<FileRevisions>,
}

views_from_state! { UnsavedChanges {
    exit_wait: ExitWait[id: ()] => { ExitPending(id) }
} }

impl ComputeView<ExitPending> for ExitWait {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) {}
}

/// Место вопроса о правках.
const UNSAVED_QUESTION: RequestSlot = RequestSlot::new("unsaved");
/// Место вопроса о правках при смене проекта.
const SWITCH_PROJECT: RequestSlot = RequestSlot::new("leave");

/// Варианты вопроса; надпись "Сохранить" - по отмеченным строкам.
const DISCARD_BUTTON: usize = 0;
const CANCEL_BUTTON: usize = 1;
const SAVE_BUTTON: usize = 2;

/// Вопрос о правках в `files`: закрыть окно (`exit`) или вкладки.
fn question(exit: bool, files: &FileRevisions) -> PopupRequest {
    let title = match exit {
        true => UiText::SaveBeforeQuit,
        false => UiText::SaveBeforeClose,
    };
    let row = |path: &PathBuf| (path.to_string_lossy().into_owned(), true);

    PopupRequest::Question(PopupQuestion {
        title: t(title).into(),
        text: t(UiText::UnsavedWillBeLost).into(),
        checks: files.keys().map(row).collect(),
        paths: true,
        options: vec![
            QuestionOption::danger(t(UiText::DontSave)),
            QuestionOption::new(t(UiText::Cancel)),
            QuestionOption::new(""),
        ],
        primary: SAVE_BUTTON,
        cancel: Some(CANCEL_BUTTON),
        save: Some((SAVE_BUTTON, exit)),
        ..PopupQuestion::default()
    })
}

/// Файлы открытого вопроса.
struct UnsavedQuestion {
    files: FileRevisions,
    /// Ревизии его строк: по ним флажок находит свой файл и после переименования.
    rows: Vec<u64>,
}

impl UnsavedQuestion {
    /// Отмеченные и прочие файлы ответа.
    fn split(self, checks: &[bool]) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let on = |known: &u64| {
            self.rows
                .iter()
                .zip(checks)
                .any(|(row, &on)| on && row == known)
        };
        let (on, off): (FileRevisions, FileRevisions) =
            self.files.into_iter().partition(|(_, it)| on(it));

        (on.into_keys().collect(), off.into_keys().collect())
    }
}

fn is_dirty(path: &PathBuf, cx: &Cx<UnsavedChanges>) -> bool {
    cx.read::<Text>(path).is_some_and(|text| text.dirty)
}

/// Нынешнее на диске, и ничего не пишется.
fn is_written(path: &PathBuf, cx: &Cx<UnsavedChanges>) -> bool {
    !is_dirty(path, cx) && cx.read::<PendingWrite>(path).is_none()
}

fn revision(path: &PathBuf, cx: &Cx<UnsavedChanges>) -> Option<u64> {
    cx.read::<Text>(path).map(|text| text.revision())
}

/// Ждущее - за своими текстами: закрытых нет, переименованные - под новым именем.
fn update_paths(waiting: FileRevisions, cx: &Cx<UnsavedChanges>) -> FileRevisions {
    let now = |(path, known): (PathBuf, u64)| {
        let moved = || cx.ids::<Text>().find(|it| revision(it, cx) == Some(known));
        let now = match revision(&path, cx) {
            Some(_) => Some(path),
            None => moved().cloned(),
        };

        now.map(|path| (path, known))
    };

    waiting.into_iter().filter_map(now).collect()
}

impl UnsavedChanges {
    /// Закрывает окно: идёт запись - после неё, есть правки - с вопросом.
    fn quit(&mut self, cx: &mut Cx<Self>) {
        if cx.ids::<PendingWrite>().next().is_some() {
            self.exit_wait.insert((), ExitWait::WritesEnd, cx);
            return;
        }
        let dirty = cx.ids::<Text>().filter(|path| is_dirty(path, cx));
        let dirty: Vec<PathBuf> = dirty.cloned().collect();
        if dirty.is_empty() {
            return cx.send(SessionMsg::Exit);
        }
        let question = self.prepare_question(true, dirty, cx);
        cx.ask::<Popup>(question, UNSAVED_QUESTION, UnsavedChangesMsg::QuitAnswered);
    }

    /// Закрывает правленые тексты: чьё нынешнее уже пишется - после записи, прочие - с вопросом.
    fn close(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        let written = |path: &PathBuf| cx.read::<PendingWrite>(path).copied() == revision(path, cx);
        let (written, asked): (Vec<_>, Vec<_>) = paths.into_iter().partition(written);
        self.close_written(written, cx);
        if asked.is_empty() {
            return;
        }
        let question = self.prepare_question(false, asked, cx);
        cx.ask::<Popup>(question, UNSAVED_QUESTION, UnsavedChangesMsg::CloseAnswered);
    }

    /// Вопрос о файлах `paths` открывается.
    fn prepare_question(&mut self, exit: bool, paths: Vec<PathBuf>, cx: &Cx<Self>) -> PopupRequest {
        let waiting = Self::file_revisions(paths, cx);
        let question = question(exit, &waiting);
        let rows = waiting.values().copied().collect();
        self.open_question = Some(UnsavedQuestion {
            files: waiting,
            rows,
        });

        question
    }

    fn file_revisions(paths: Vec<PathBuf>, cx: &Cx<Self>) -> FileRevisions {
        let known = |path: PathBuf| revision(&path, cx).map(|known| (path, known));

        paths.into_iter().filter_map(known).collect()
    }

    /// Сменить проект: правок нет - сразу, есть - с вопросом; прежний спросивший получает отказ.
    fn switch_project(&mut self, responder: Responder<UnsavedChanges>, cx: &mut Cx<Self>) {
        self.answer_switch(false, cx);
        let dirty = cx.ids::<Text>().filter(|path| is_dirty(path, cx));
        let dirty: Vec<PathBuf> = dirty.cloned().collect();
        if dirty.is_empty() {
            return cx.answer(responder, Reply::Answered(true));
        }
        let waiting = Self::file_revisions(dirty, cx);
        let question = question(false, &waiting);
        let rows = waiting.values().copied().collect();
        self.switch_question = Some(UnsavedQuestion {
            files: waiting,
            rows,
        });
        self.project_switch = Some(ProjectSwitch {
            responder,
            files_to_save: None,
        });
        cx.ask::<Popup>(question, SWITCH_PROJECT, UnsavedChangesMsg::SwitchAnswered);
    }

    /// Ответ о смене проекта; открытый вопрос о ней отменён.
    fn answer_switch(&mut self, go: bool, cx: &mut Cx<Self>) {
        if self.switch_question.take().is_some() {
            cx.cancel(SWITCH_PROJECT);
        }
        if let Some(ProjectSwitch { responder, .. }) = self.project_switch.take() {
            cx.answer(responder, Reply::Answered(go));
        }
    }

    /// Смена проекта ждала записи - отказ.
    fn cancel_waiting_switch(&mut self, cx: &mut Cx<Self>) {
        if self
            .project_switch
            .as_ref()
            .is_some_and(|it| it.files_to_save.is_some())
        {
            self.answer_switch(false, cx);
        }
    }

    /// Вкладки закроются, когда нынешнее в них записано.
    fn close_written(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        self.closing.extend(Self::file_revisions(paths, cx));
        self.complete_pending(cx);
    }

    /// Отложенное - по опубликованному: записано всё, о чём ответили "Сохранить", - сделано;
    /// текст правлен дальше - вкладка остаётся; всё под вопросом записано или закрыто - вопрос
    /// отменён, а о перечитанном с диска он стоит.
    fn complete_pending(&mut self, cx: &mut Cx<Self>) {
        let waits = matches!(self.exit_wait.get(&()), Some(ExitWait::Confirmed(_)));
        if waits && let Some(ExitWait::Confirmed(waiting)) = self.exit_wait.get_mut(&(), cx) {
            *waiting = update_paths(std::mem::take(waiting), cx);
            if waiting.keys().all(|path| is_written(path, cx)) {
                self.exit_wait.remove(&(), cx);
                cx.send(SessionMsg::Exit);
            }
        }
        if let Some(ProjectSwitch {
            files_to_save: Some(waiting),
            ..
        }) = &mut self.project_switch
        {
            *waiting = update_paths(std::mem::take(waiting), cx);
            if waiting.keys().all(|path| is_written(path, cx)) {
                self.answer_switch(true, cx);
            }
        }
        if let Some(UnsavedQuestion { files: asked, .. }) = &mut self.switch_question {
            *asked = update_paths(std::mem::take(asked), cx);
            if asked.keys().all(|path| !is_dirty(path, cx)) {
                self.answer_switch(true, cx);
            }
        }
        self.closing = update_paths(std::mem::take(&mut self.closing), cx);
        self.closing
            .retain(|path, known| revision(path, cx) == Some(*known));
        let done = self.closing.extract_if(.., |path, _| is_written(path, cx));
        let paths: Vec<PathBuf> = done.map(|(path, _)| path).collect();
        if !paths.is_empty() {
            cx.send(TextsMsg::CloseDiscarding { paths });
        }
        let Some(UnsavedQuestion { files: asked, .. }) = &mut self.open_question else {
            return;
        };
        *asked = update_paths(std::mem::take(asked), cx);
        let same = |path, known: &u64| revision(path, cx) == Some(*known);
        if asked
            .iter()
            .all(|(path, known)| same(path, known) && !is_dirty(path, cx))
        {
            self.open_question = None;
            cx.cancel(UNSAVED_QUESTION);
        }
    }
}

impl Component for UnsavedChanges {
    const ID: ComponentId = ComponentId::UnsavedChanges;
    const WATCHES: &'static [ViewTypeId] = &[ViewTypeId::Text, ViewTypeId::PendingWrite];
    type Msg = UnsavedChangesMsg;
    type Event = crate::exec::Never;

    /// Согласие - только выбор; отменённый вопрос и сброс отвечающего - отказ от действия.
    fn handle(&mut self, msg: UnsavedChangesMsg, cx: &mut Cx<Self>) {
        match msg {
            UnsavedChangesMsg::Quit => self.quit(cx),
            UnsavedChangesMsg::Close(paths) => self.close(paths, cx),
            UnsavedChangesMsg::QuitAnswered(answer) => {
                let Some(asked) = self.open_question.take() else {
                    return;
                };
                match answer {
                    Reply::Answered(PopupAnswer::Button {
                        option: SAVE_BUTTON,
                        checks,
                    }) => {
                        let (paths, _) = asked.split(&checks);
                        let waiting = ExitWait::Confirmed(Self::file_revisions(paths.clone(), cx));
                        self.exit_wait.insert((), waiting, cx);
                        cx.send(TextsMsg::SaveAnswered(paths));
                        self.complete_pending(cx);
                    }
                    Reply::Answered(PopupAnswer::Button {
                        option: DISCARD_BUTTON,
                        ..
                    }) => cx.send(SessionMsg::Exit),
                    _ => {}
                }
            }
            UnsavedChangesMsg::SwitchProject(responder) => self.switch_project(responder, cx),
            UnsavedChangesMsg::SwitchAnswered(answer) => {
                let Some(asked) = self.switch_question.take() else {
                    return;
                };
                match answer {
                    Reply::Answered(PopupAnswer::Button {
                        option: SAVE_BUTTON,
                        checks,
                    }) => {
                        let (paths, _) = asked.split(&checks);
                        if let Some(leaving) = &mut self.project_switch {
                            leaving.files_to_save = Some(Self::file_revisions(paths.clone(), cx));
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
                let Some(asked) = self.open_question.take() else {
                    return;
                };
                match answer {
                    Reply::Answered(PopupAnswer::Button {
                        option: SAVE_BUTTON,
                        checks,
                    }) => {
                        let (save, paths) = asked.split(&checks);
                        cx.send(TextsMsg::CloseDiscarding { paths });
                        cx.send(TextsMsg::SaveAnswered(save.clone()));
                        self.close_written(save, cx);
                    }
                    Reply::Answered(PopupAnswer::Button {
                        option: DISCARD_BUTTON,
                        ..
                    }) => {
                        let paths = asked.files.into_keys().collect();
                        cx.send(TextsMsg::CloseDiscarding { paths });
                    }
                    _ => {}
                }
            }
        }
    }

    /// Действие пользователя отменяет отложенное закрытие окна; отказ записи и сброс того, кто
    /// пишет, - и вкладок.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::UserInput(_)) => {
                self.exit_wait.remove(&(), cx);
                self.cancel_waiting_switch(cx);
            }
            Event::Exec(ExecEvent::ComponentPanicked(ComponentId::Disk | ComponentId::Texts))
            | Event::Disk(DiskEvent::Written {
                failure: Some(_), ..
            }) => {
                self.exit_wait.remove(&(), cx);
                self.closing.clear();
                self.cancel_waiting_switch(cx);
            }
            Event::Disk(DiskEvent::Written { failure: None, .. }) => {
                if let Some(ExitWait::WritesEnd) = self.exit_wait.get(&())
                    && cx.ids::<PendingWrite>().next().is_none()
                {
                    self.exit_wait.remove(&(), cx);
                    self.quit(cx);
                }
            }
            _ => {}
        }
    }

    fn changed(&mut self, _: &ViewId, cx: &mut Cx<Self>) {
        self.complete_pending(cx);
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = UnsavedChanges::default();
    }
}

/// Смена проекта спрашивает `UnsavedChanges`: несохранённое не теряется молча.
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
