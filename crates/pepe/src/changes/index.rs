//! Файлы вкладки "Изменения": добавить в индекс и убрать, открыть, откатить к последнему коммиту.

use std::path::{Path, PathBuf};

use pepe_lib::{
    editor::tabs::PathForm,
    infra::{failure::Failure, process::LOCAL_TIMEOUT},
    vcs::status::line_totals,
};
use pepe_ui::{
    git_status::GitStatus,
    keys::KeyAction,
    text::{Phrase, UiText, shown, t},
};

use super::{
    Changes,
    msg::{ChangeTotals, ChangesMsg},
    rows::{ChangedFile, Group, Row},
};
use crate::{
    diffs::msg::{CompareRequest, ComparedSource, DiffsMsg, StartAt},
    exec::{
        Cx, Reply,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    popup::{
        Popup,
        msg::{PopupAnswer, PopupQuestion, PopupRequest, QuestionOption},
    },
    system::{System, UserResult, refusal_text},
    texts::{
        msg::{JumpCause, OpenParams, TextsMsg},
        view::Text,
    },
    vcs::{
        Vcs,
        msg::{GitWrite, WriteResult},
    },
};

const TOTALS: RequestSlot = RequestSlot::new("totals");
const REVERT: RequestSlot = RequestSlot::new("revert-file");
const REVERT_QUESTION: RequestSlot = RequestSlot::new("revert-question");

/// Пути для git: он читает их из ввода через нулевой байт и берёт буквально.
pub(super) fn path_command(name: &'static str, options: &[&'static str]) -> Vec<&'static str> {
    let paths_from_input = ["--pathspec-from-file=-", "--pathspec-file-nul"];

    [&["--literal-pathspecs", name], options, &paths_from_input].concat()
}

fn totals(system: &dyn System, root: &Path) -> Option<ChangeTotals> {
    let diff = |options: &[&str]| {
        let arguments = [&["diff", "--numstat", "-z"], options].concat();
        let output = system.git(root, &arguments, LOCAL_TIMEOUT).ok()?;
        let totals = line_totals(&output).into_iter();

        Some(
            totals
                .map(|(path, lines)| (path.to_owned(), lines))
                .collect(),
        )
    };
    let list = ["ls-files", "--others", "--exclude-standard", "-z"];
    let untracked = system.git(root, &list, LOCAL_TIMEOUT).ok()?;
    let mut names = untracked.split_terminator('\0');
    let paths: Vec<PathBuf> = (names.by_ref())
        .take(super::view::MAX_UNTRACKED)
        .map(PathBuf::from)
        .collect();
    let is_untracked_cut = names.next().is_some();
    let counts = system.line_counts(root, &paths);
    let names = paths.iter().map(|path| path.to_string_lossy().into_owned());

    Some(ChangeTotals {
        staged: diff(&["--cached"])?,
        unstaged: diff(&[])?,
        untracked: names.zip(counts).collect(),
        is_untracked_cut,
    })
}

impl Changes {
    pub(super) fn ask_totals(&self, cx: &mut Cx<Self>) {
        let Some(repository) = &self.repository else {
            return;
        };
        let (root, serial) = (repository.toplevel.clone(), repository.serial);
        let query = Query::new(WorkQueue::Git, move |system| totals(system, &root));
        cx.query(query.in_slot(TOTALS), move |answer| {
            ChangesMsg::Totals(serial, answer)
        });
    }

    pub(super) fn totals_received(
        &mut self,
        serial: u64,
        answer: Answer<Option<ChangeTotals>>,
        cx: &mut Cx<Self>,
    ) {
        let is_current = |repository: &std::sync::Arc<_>| {
            let repository: &crate::vcs::view::RepositoryView = repository;

            repository.serial == serial
        };
        let (Answer::Cached(Some(totals)) | Answer::Fresh(Some(totals))) = answer else {
            return;
        };
        if self.repository.as_ref().is_some_and(is_current) {
            self.totals = totals;
            self.update_rows(cx);
        }
    }

    fn file_path(&self, file: &ChangedFile) -> Option<PathBuf> {
        Some(self.toplevel()?.join(&file.path))
    }

    /// Показывает изменения выбранного файла во вкладке "Сравнение", а файл с конфликтом - в окне
    /// "Слияние".
    pub(super) fn compare_selected(&mut self, cx: &mut Cx<Self>) {
        let Some(file) = self.tab.get(&()).and_then(|tab| tab.selected_file()) else {
            return;
        };
        if file.group == Group::Conflicts {
            return cx.send(DiffsMsg::Merge(Some(file.path.clone())));
        }
        cx.send(DiffsMsg::Compare(CompareRequest {
            source: match &self.since_point {
                Some(since_point) => ComparedSource::SincePoint(since_point.point.commit.clone()),
                None => ComparedSource::WorkingCopy,
            },
            file: Some(file.compared_file()),
            start_at: StartAt::First,
            keeps_focus: true,
        }));
    }

    /// Открывает выбранный файл; удалённого на диске нет.
    pub(super) fn open_selected(&mut self, is_aside: bool, cx: &mut Cx<Self>) {
        let Some(file) = self.tab.get(&()).and_then(|tab| tab.selected_file()) else {
            return;
        };
        if file.status == GitStatus::Deleted {
            return;
        }
        let Some(path) = self.file_path(file) else {
            return;
        };
        let params = OpenParams {
            in_other_pane: is_aside,
            show: true,
            keep_focus: true,
            cause: JumpCause::Jump,
            ..OpenParams::default()
        };
        cx.send(TextsMsg::Open {
            path,
            at: None,
            params,
        });
    }

    /// Говорит, почему действие `action` не для выбранного подмодуля; `false` - выбран файл.
    pub(super) fn refuse_submodule(&self, action: KeyAction, cx: &mut Cx<Self>) -> bool {
        let file = self.tab.get(&()).and_then(|tab| tab.selected_file());
        let is_submodule = file.is_some_and(|file| file.submodule.is_some());
        if is_submodule {
            let text = match action {
                KeyAction::GitRevertFile => UiText::RevertSubmodule,
                _ => UiText::SubmoduleHasNoText,
            };
            cx.tell(UiText::Changes, text);
        }

        is_submodule
    }

    pub(super) fn copy_path(&self, action: KeyAction, cx: &mut Cx<Self>) {
        let file = self.tab.get(&()).and_then(|tab| tab.selected_file());
        let path = file.and_then(|file| self.file_path(file));
        let (Some(path), Some(form)) = (path, PathForm::of_act(action)) else {
            return;
        };
        let root = cx.views().project().cloned().unwrap_or_default();
        let shown_path = form.format(&path, &root);
        cx.tell_done(UiText::Changes, Phrase::CopiedText(shown(&shown_path)));
        cx.copy(shown_path);
    }

    /// Пробел: переносит выбранный файл в индекс или из него.
    pub(super) fn toggle_selected(&mut self, cx: &mut Cx<Self>) {
        let file = self.tab.get(&()).and_then(|tab| tab.selected_file());
        if let Some(file) = file.cloned() {
            self.move_files(file.group, vec![file], cx);
        }
    }

    /// Кнопка строки `row`: файл или вся группа.
    pub(super) fn press_row_button(&mut self, row: usize, cx: &mut Cx<Self>) {
        let Some(tab) = self.tab.get(&()) else {
            return;
        };
        let (group, files) = match tab.rows.get(row) {
            Some(Row::File(file)) => (file.group, vec![file.clone()]),
            Some(Row::Group(group, ..)) => {
                let files = tab.rows.iter().filter_map(Row::file);

                (
                    *group,
                    files.filter(|it| it.group == *group).cloned().collect(),
                )
            }
            None => return,
        };
        let is_cut = matches!(tab.rows.get(row), Some(Row::Group(_, _, true)));
        // В списке новые файлы не все, а `git status` называет их директории целиком.
        let entries = (self.repository.iter().filter(|_| is_cut))
            .flat_map(|repository| repository.entries.iter())
            .filter(|entry| entry.unstaged == Some(GitStatus::Untracked));
        let folders: Vec<String> = entries.map(|entry| entry.path.clone()).collect();
        self.move_paths(group, &files, folders, cx);
    }

    fn move_files(&mut self, group: Group, files: Vec<ChangedFile>, cx: &mut Cx<Self>) {
        self.move_paths(group, &files, Vec::new(), cx);
    }

    /// Добавляет файлы `files` и пути `more_paths` в индекс целиком, а из группы "В индексе" -
    /// убирает.
    fn move_paths(
        &mut self,
        group: Group,
        files: &[ChangedFile],
        more_paths: Vec<String>,
        cx: &mut Cx<Self>,
    ) {
        if group.button().is_none() || files.is_empty() {
            return;
        }
        let is_staging = group != Group::Staged;
        if is_staging && self.refuse_unsaved(files, cx) {
            return;
        }
        let Some(root) = self.toplevel() else {
            return;
        };
        // У переименованного в индексе два имени: новое добавлено, а прежнее удалено.
        let paths = files.iter().flat_map(|file| {
            let original = file.original.as_deref().filter(|_| !is_staging);

            [Some(&*file.path), original].into_iter().flatten()
        });
        let paths = paths.chain(more_paths.iter().map(String::as_str));
        let input: String = paths.flat_map(|path| [path, "\0"]).collect();
        let command = match is_staging {
            true => path_command("add", &["-A"]),
            false => path_command("reset", &["-q"]),
        };
        let write = GitWrite::new(move |system, _, observer| {
            system.git_for_user(&root, &command, Some(&input), observer)
        });
        self.index_request_count += 1;
        let slot = RequestSlot::indexed("index", Path::new(""), self.index_request_count);
        cx.ask::<Vcs>(write, slot, ChangesMsg::IndexChanged);
    }

    /// Говорит, что у файлов есть несохранённые правки: git их не увидит.
    pub(super) fn refuse_unsaved(&self, files: &[ChangedFile], cx: &mut Cx<Self>) -> bool {
        let is_dirty = |file: &ChangedFile| {
            let path = self.file_path(file);
            let text = path.and_then(|path| cx.read::<Text>(&path));

            text.is_some_and(|text| text.is_dirty)
        };
        let has_unsaved = files.iter().any(is_dirty);
        if has_unsaved {
            let save = cx.style().keys.get(KeyAction::FileSave);
            cx.tell(UiText::Changes, Phrase::SaveBeforeBranch(shown(save)));
        }

        has_unsaved
    }

    pub(super) fn index_changed(&mut self, reply: Reply<WriteResult>, cx: &mut Cx<Self>) {
        let failure = match reply {
            Reply::Answered(Ok(UserResult::Refused { output, log })) => {
                Failure::new(UiText::IndexNotChanged, refusal_text(&output, &log))
            }
            Reply::Answered(Err(error)) => error.of(UiText::IndexNotChanged),
            _ => return,
        };
        cx.tell_failure(UiText::Changes, failure);
    }

    /// "Откатить файл": спрашивает, вернуть ли файл к последнему коммиту.
    pub(super) fn ask_revert(&mut self, cx: &mut Cx<Self>) {
        let Some(file) = self.tab.get(&()).and_then(|tab| tab.selected_file()) else {
            return;
        };
        if file.group == Group::SincePoint {
            return;
        }
        if file.group == Group::Conflicts {
            return cx.refuse(UiText::ConflictsRemain);
        }
        let file = file.clone();
        if self.refuse_unsaved(std::slice::from_ref(&file), cx) {
            return;
        }
        let note = match file.is_new {
            true => UiText::RevertNewFileNote,
            false => UiText::RevertFileNote,
        };
        let question = PopupQuestion {
            title: t(UiText::RevertFileTitle).into(),
            name: file.path.rsplit('/').next().unwrap_or_default().into(),
            text: t(note).into(),
            options: vec![
                QuestionOption::new(t(UiText::Dismiss)),
                QuestionOption::danger(t(UiText::RevertFileButton)),
            ],
            primary: 0,
            cancel: Some(0),
            warning: true,
            ..PopupQuestion::default()
        };
        cx.ask::<Popup>(
            PopupRequest::Question(question),
            REVERT_QUESTION,
            move |reply| ChangesMsg::RevertAnswered(file.path.clone(), reply),
        );
    }

    pub(super) fn revert_answered(
        &mut self,
        path: String,
        reply: Reply<PopupAnswer>,
        cx: &mut Cx<Self>,
    ) {
        if !matches!(
            reply,
            Reply::Answered(PopupAnswer::Button { option: 1, .. })
        ) {
            return;
        }
        // Пока окошко было открыто, список мог смениться.
        let files = self.tab.get(&()).map(|tab| &tab.rows).into_iter().flatten();
        let file = (files.filter_map(Row::file)).find(|file| file.path == path);
        let (Some(file), Some(repository)) = (file.cloned(), &self.repository) else {
            return;
        };
        let (root, git_dir) = (repository.toplevel.clone(), repository.git_dir.clone());
        let reason = Phrase::BeforeFileRevert(shown(&file.path)).to_string();
        let write = GitWrite::new(move |system, _, observer| {
            let point = system.make_point(&root, &git_dir, &reason, observer)?;
            if point.is_none() {
                return Ok(UserResult::Stopped);
            }
            let paths = [Some(&*file.path), file.original.as_deref()];
            let input = |paths: &[Option<&str>]| -> String {
                (paths.iter().flatten())
                    .flat_map(|path| [*path, "\0"])
                    .collect()
            };
            let unstage = path_command("reset", &["-q"]);
            let unstage_result =
                system.git_for_user(&root, &unstage, Some(&input(&paths)), observer)?;
            if !matches!(unstage_result, UserResult::Done { .. }) {
                return Ok(unstage_result);
            }
            if file.is_new || file.original.is_some() {
                system.trash(&root.join(&file.path))?;
            }
            // Прежнее содержимое есть у прежнего имени: у нового файла возвращать нечего.
            let old_name = file
                .original
                .as_deref()
                .or((!file.is_new).then_some(&*file.path));
            let Some(old_name) = old_name else {
                return Ok(unstage_result);
            };
            let restore = path_command("checkout", &["HEAD"]);

            system.git_for_user(&root, &restore, Some(&input(&[Some(old_name)])), observer)
        });
        cx.ask::<Vcs>(write.changing_files(), REVERT, ChangesMsg::Reverted);
    }

    pub(super) fn handle_revert_result(&mut self, reply: Reply<WriteResult>, cx: &mut Cx<Self>) {
        self.ask_points(cx);
        match reply {
            Reply::Answered(Ok(UserResult::Refused { log, .. })) => cx.tell_failure(
                UiText::RevertFileTitle,
                Failure::new(UiText::FileNotReverted, log),
            ),
            Reply::Answered(Ok(_)) => {
                cx.tell_done(UiText::RevertFileTitle, UiText::FileReverted);
            }
            Reply::Answered(Err(error)) => {
                cx.tell_failure(UiText::RevertFileTitle, error.of(UiText::FileNotReverted))
            }
            Reply::Withdrawn | Reply::ServiceReset => {}
        }
    }
}
