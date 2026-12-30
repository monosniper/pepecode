//! Вкладка "История": коммиты, которые меняли файл или его строки, поиск по ним и то, что поменял
//! выбранный. Изменения коммита показывает то же сравнение, что и во вкладке "Сравнение".

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_core::{Buffer, Snapshot, diff::line_changes};
use pepe_lib::{
    infra::{failure::Failure, process::LOCAL_TIMEOUT},
    vcs::{
        history::{FileCommit, file_command, file_commits, line_commits, lines_command, old_lines},
        objects::Object,
    },
    viewers::markdown_page::{GitPage, is_own_page},
};
use pepe_ui::{
    draw::{
        FieldLayout, Icon,
        parts::{CommitRow, HistoryLayout, HistorySpot, HistoryView, Painter, commit_row_height},
    },
    git_status::GitStatus,
    keys::{KeyAction, Mods},
    text::{Phrase, UiText, shown, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Diffs,
    comparison::Comparison,
    msg::{
        CommitMenuItem, CompareRequest, ComparedFile, ComparedSource, DiffsMsg, HistoryOf,
        HistoryRequest, StartAt,
    },
};
use crate::{
    changes::{msg::ChangesMsg, view::ChangedFiles},
    exec::{
        Cx, Reply, ViewReader,
        view::{HeldModifiers, Point},
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    panes::view::ShownFiles,
    popup::{
        Popup,
        msg::{Anchor, Item, ItemIcon, MenuRequest, PopupAnswer, PopupRequest},
    },
    system::{ClipboardRead, System},
    texts::{
        msg::{JumpCause, OpenParams, TextsMsg},
        view::{Caret, Text},
    },
    vcs::{
        msg::VcsMsg,
        view::{CommittedFile, ComparedCommit},
    },
    widget::{
        concat_actions,
        field::{self, Field, FieldOutcome},
        list::{List, Rows},
        with_measuring_pen,
    },
};

const PAGE: RequestSlot = RequestSlot::new("history page");
const COMMITS: RequestSlot = RequestSlot::new("history");
const COMMIT_MENU: RequestSlot = RequestSlot::new("commit menu");

const OWN_ACTIONS: &[KeyAction] = &[
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListAccept,
    KeyAction::CodeNextChange,
    KeyAction::CodePrevChange,
    KeyAction::GitOpenFile,
];
pub(super) const ACTIONS: &[KeyAction] =
    &concat_actions::<{ OWN_ACTIONS.len() + field::ACTS.len() }>(&[OWN_ACTIONS, field::ACTS]);

/// Чья история показана.
#[derive(Clone, Debug)]
pub(super) struct Subject {
    /// Путь от корня репозитория и полный.
    name: String,
    file: PathBuf,
    /// Имя в последнем коммите, если с тех пор файл переименован.
    original: Option<String>,
    lines: Option<(Range<usize>, LinesOf)>,
}

/// Где стоят строки, чью историю показывают.
#[derive(Clone, Debug)]
enum LinesOf {
    /// В нынешнем тексте.
    Text(Snapshot),
    /// В файле из этого коммита: в нынешнем тексте их может уже не быть.
    Commit(CommittedFile),
}

/// Список коммитов слева от сравнения.
pub(super) struct History {
    subject: Subject,
    /// Показана история строк, а не всего файла.
    is_of_lines: bool,
    /// `None` - ещё читаются.
    commits: Option<Vec<FileCommit>>,
    /// Почему коммитов нет.
    error: Option<String>,
    /// Номера коммитов, подходящих под набранное.
    rows: Vec<usize>,
    pub(super) field: Field,
    pub(super) list: List,
}

impl History {
    fn commit_at(&self, row: usize) -> Option<&FileCommit> {
        self.commits.as_ref()?.get(*self.rows.get(row)?)
    }

    pub(super) fn selected(&self) -> Option<&FileCommit> {
        self.commit_at(self.list.selected())
    }

    /// Оставляет коммиты, у которых набранное есть в сообщении, имени автора или хеше.
    fn filter(&mut self) {
        let query = self.field.text().trim().to_lowercase();
        let is_found = |it: &FileCommit| {
            let commit = &it.commit;

            commit.subject.to_lowercase().contains(&query)
                || commit.author.to_lowercase().contains(&query)
                || commit.hash.starts_with(&query)
        };
        let commits = self.commits.iter().flatten().enumerate();
        self.rows = commits
            .filter(|(_, commit)| is_found(commit))
            .map(|(index, _)| index)
            .collect();
    }

    fn title(&self) -> String {
        match &self.subject.lines {
            Some((lines, _)) if self.is_of_lines && lines.len() == 1 => {
                Phrase::LineHistory(lines.start + 1).to_string()
            }
            Some((lines, _)) if self.is_of_lines => Phrase::LinesHistory {
                first: lines.start + 1,
                last: lines.end,
            }
            .to_string(),
            _ => t(UiText::FileHistory).to_owned(),
        }
    }

    fn note(&self) -> &str {
        match &self.error {
            Some(error) => error,
            None if self.commits.is_none() => t(UiText::LoadingShort),
            None if self.rows.is_empty() => t(UiText::NoCommitsFound),
            None => "",
        }
    }

    pub(super) fn paint(
        &self,
        painter: &mut Painter,
        layout: &HistoryLayout,
        now: Instant,
        hovered: Option<HistorySpot>,
    ) {
        let name = Path::new(&self.subject.name).file_name();
        let name = name.map(|name| name.to_string_lossy()).unwrap_or_default();
        let (title, counter) = (
            self.title(),
            Phrase::CommitCount(self.rows.len()).to_string(),
        );
        let footer = Phrase::HistoryOf(shown(name)).to_string();
        let view = HistoryView {
            title: &title,
            counter: if self.commits.is_some() { &counter } else { "" },
            input: self.field.input(),
            is_of_lines: self.is_of_lines,
            has_lines: self.subject.lines.is_some(),
            note: self.note(),
            footer: &footer,
        };
        let size = (commit_row_height(painter), layout.list.height);
        let details: Vec<(usize, String, i32)> = (self.list.visible(size, self.rows.len(), now))
            .filter_map(|(row, top)| {
                let commit = self.commit_at(row)?;

                Some((
                    row,
                    format!("{} · {}", commit.commit.author, commit.date),
                    top,
                ))
            })
            .collect();
        let rows = details.iter().filter_map(|(row, detail, top)| {
            let commit = &self.commit_at(*row)?.commit;
            let commit_row = CommitRow {
                hash: &commit.short_hash,
                subject: &commit.subject,
                detail,
            };

            Some((*row, commit_row, *top))
        });
        layout.paint(painter, &view, rows, (self.list.selected(), hovered));
    }

    /// Что под точкой `at` списка.
    pub(super) fn under(
        &self,
        painter: &Painter,
        layout: &HistoryLayout,
        (at, now): ((f64, f64), Instant),
    ) -> Option<HistorySpot> {
        let size = (commit_row_height(painter), layout.list.height);
        let y = at.1 - layout.list.top as f64;
        let row = self.list.row_at(y, size, self.rows.len(), now);

        layout.under(at, row, self.subject.lines.is_some())
    }
}

/// Читает историю из git.
fn read(
    system: &dyn System,
    root: &Path,
    subject: &Subject,
    is_of_lines: bool,
) -> Result<Vec<FileCommit>, Failure> {
    let name = subject.original.as_ref().unwrap_or(&subject.name);
    let call = |arguments: Vec<String>| {
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();

        system.git(root, &arguments, LOCAL_TIMEOUT)
    };
    let Some((lines, lines_of)) = subject.lines.as_ref().filter(|_| is_of_lines) else {
        return Ok(file_commits(&call(file_command(name))?, name));
    };
    let text = match lines_of {
        LinesOf::Text(text) => text,
        LinesOf::Commit(CommittedFile { commit, name, .. }) => {
            return Ok(line_commits(&call(lines_command(commit, name, lines))?));
        }
    };
    let committed_text = match system.git_object(root, &format!("HEAD:{name}"))? {
        Object::Bytes(bytes) => Buffer::decoded(Path::new(name), &bytes, Some(text.encoding())),
        Object::Missing | Object::TooLarge => return Ok(Vec::new()),
    };
    // Git считает строки последнего коммита, а не текста с правками.
    let changes = line_changes(&committed_text.snapshot(), text);
    match old_lines(&changes, lines) {
        Some(lines) => Ok(line_commits(&call(lines_command("HEAD", name, &lines))?)),
        None => Err(UiText::LinesNotCommitted.into()),
    }
}

impl Diffs {
    pub(super) fn show_history(&mut self, request: HistoryRequest, cx: &mut Cx<Self>) {
        let active_path = || cx.read::<ShownFiles>(&())?.active().cloned();
        let Some(path) = request
            .path
            .or_else(active_path)
            .filter(|path| !is_own_page(path))
        else {
            return cx.refuse(UiText::NoHistory);
        };
        let toplevel = cx.read::<ComparedCommit>(&()).map(|it| it.toplevel.clone());
        let name = toplevel.and_then(|root| Some(path.strip_prefix(root).ok()?.to_owned()));
        let Some(name) = name.map(|name| name.to_string_lossy().into_owned()) else {
            return cx.refuse(UiText::NoHistory);
        };
        let text = cx.read::<Text>(&path).filter(|text| text.is_supported);
        let lines = match request.of {
            HistoryOf::File => None,
            HistoryOf::Line(line) => Some(line..line + 1),
            HistoryOf::Selection => cx.read::<Caret>(&path).map(|caret| match caret.selection {
                // Выделение до начала строки саму эту строку не берёт.
                Some((start, end)) if end.column == 0 && end.line > start.line => {
                    start.line..end.line
                }
                Some((start, end)) => start.line..end.line + 1,
                None => caret.position.line..caret.position.line + 1,
            }),
        };
        let files = cx.read::<ChangedFiles>(&());
        let changed_file = files.and_then(|files| files.iter().find(|file| file.path == name));
        let subject = Subject {
            original: changed_file.and_then(|file| file.original.clone()),
            name,
            file: path,
            lines: lines.zip(text.map(|text| LinesOf::Text(text.snapshot.clone()))),
        };
        self.open_history(subject, cx);
    }

    /// Показывает историю строки `line` файла `file`, каким он записан в коммите.
    pub(super) fn show_committed_line(
        &mut self,
        file: CommittedFile,
        line: usize,
        cx: &mut Cx<Self>,
    ) {
        let toplevel = cx.read::<ComparedCommit>(&()).map(|it| &it.toplevel);
        if toplevel != Some(&file.toplevel) {
            return cx.refuse(UiText::NoHistory);
        }
        // Файл, переименованный после коммита, открывают и называют по-новому.
        let files = cx
            .read::<ChangedFiles>(&())
            .into_iter()
            .flat_map(|files| files.iter());
        let renamed_file = files
            .into_iter()
            .find(|it| it.original.as_ref() == Some(&file.name));
        let name = renamed_file.map_or_else(|| file.name.clone(), |it| it.path.clone());
        let subject = Subject {
            file: file.toplevel.join(&name),
            name,
            original: renamed_file.map(|_| file.name.clone()),
            lines: Some((line..line + 1, LinesOf::Commit(file))),
        };
        self.open_history(subject, cx);
    }

    /// Открывает вкладку "История": сначала записывается файл её страницы.
    fn open_history(&mut self, subject: Subject, cx: &mut Cx<Self>) {
        self.pending_history = Some(subject);
        let query = Query::new(WorkQueue::Reads, |system| {
            system.write_markdown_page(GitPage::History.file_name(), "")
        });
        cx.query(query.in_slot(PAGE), DiffsMsg::HistoryPage);
    }

    pub(super) fn history_page_ready(
        &mut self,
        answer: Answer<Result<PathBuf, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let page = match answer {
            Answer::Cached(Ok(path)) | Answer::Fresh(Ok(path)) => path,
            Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) => {
                return cx.tell_failure(UiText::HistoryTab, error);
            }
            Answer::Failed => return,
        };
        let Some(subject) = self.pending_history.take() else {
            return;
        };
        let file = ComparedFile {
            path: String::new(),
            original: None,
            status: GitStatus::Modified,
        };
        let source = ComparedSource::Commits {
            old: None,
            new: String::new(),
        };
        let history = History {
            is_of_lines: subject.lines.is_some(),
            subject,
            commits: None,
            error: None,
            rows: Vec::new(),
            field: Field::new(""),
            list: List::new(0),
        };
        let mut comparison = Comparison::new(source, file);
        comparison.history = Some(history);
        self.comparison.insert(page.clone(), comparison, cx);
        cx.send(TextsMsg::Open {
            path: page.clone(),
            at: None,
            params: OpenParams {
                show: true,
                cause: JumpCause::NoHistory,
                ..OpenParams::default()
            },
        });
        self.ask_commits(&page, cx);
    }

    /// Читает коммиты; пока их нет, показаны прежние.
    fn ask_commits(&mut self, page: &PathBuf, cx: &mut Cx<Self>) {
        let root = cx.read::<ComparedCommit>(&()).map(|it| it.toplevel.clone());
        let history = self.comparison.get(page).and_then(|it| it.history.as_ref());
        let Some((root, history)) = root.zip(history) else {
            return;
        };
        let (subject, is_of_lines) = (history.subject.clone(), history.is_of_lines);
        let query = Query::new(WorkQueue::Git, move |system| {
            read(system, &root, &subject, is_of_lines)
        });
        let page = page.clone();
        cx.query(query.in_slot(COMMITS), move |answer| {
            DiffsMsg::HistoryRead(page.clone(), answer)
        });
    }

    /// Последний коммит сменился: история могла вырасти.
    pub(super) fn refresh_history(&mut self, cx: &mut Cx<Self>) {
        let pages = self.comparison.iter();
        let pages = pages.filter(|(_, it)| it.history.is_some());
        let pages: Vec<PathBuf> = pages.map(|(page, _)| page.clone()).collect();
        for page in pages {
            self.ask_commits(&page, cx);
        }
    }

    pub(super) fn history_read(
        &mut self,
        page: &PathBuf,
        answer: Answer<Result<Vec<FileCommit>, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let result = match answer {
            Answer::Cached(result) | Answer::Fresh(result) => result,
            Answer::Failed => return,
        };
        let mut selected_hash = None;
        self.edit_history(page, cx, |history| {
            selected_hash = history.selected().map(|it| it.commit.hash.clone());
            history.error = result.as_ref().err().map(Failure::full_text);
            history.commits = Some(result.unwrap_or_default());
            history.filter();
            let is_shown = |index: &usize| {
                let commit = history.commits.as_ref().and_then(|it| it.get(*index));

                commit.map(|it| &it.commit.hash) == selected_hash.as_ref()
            };
            let row = history.rows.iter().position(is_shown);
            match row {
                Some(row) => history.list.select_without_scroll(row),
                None => (history.list, selected_hash) = (List::new(0), None),
            }
        });
        if selected_hash.is_none() {
            self.show_selected(page, cx);
        }
    }

    pub(super) fn edit_history(
        &mut self,
        page: &PathBuf,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut History),
    ) {
        if let Some(history) =
            (self.comparison.get_mut(page, cx)).and_then(|it| it.history.as_mut())
        {
            edit(history);
        }
    }

    /// Показывает, что поменял выбранный коммит.
    fn show_selected(&mut self, page: &PathBuf, cx: &mut Cx<Self>) {
        let history = self.comparison.get(page).and_then(|it| it.history.as_ref());
        let Some(history) = history else {
            return;
        };
        let Some(selected) = history.selected() else {
            let note = history.note().to_owned();

            return self.show_note(page, note, cx);
        };
        let source = source_of(selected);
        let file = ComparedFile {
            path: selected.path.clone(),
            original: selected.old_path.clone(),
            status: GitStatus::Modified,
        };
        let lines = selected.lines.clone();
        self.edit_comparison(page, cx, |comparison| {
            comparison.source = source;
            comparison.files = Arc::new(vec![file.clone()]);
            comparison.shown_lines = lines;
            comparison.forget_texts();
        });
        self.open_file(page, file, StartAt::First, cx);
    }

    fn select_row(&mut self, page: &PathBuf, row: usize, cx: &mut Cx<Self>) {
        let mut is_changed = false;
        self.edit_history_list(page, cx, |list, rows, now| {
            is_changed = list.selected() != row;
            list.select(row, rows, now);
        });
        if is_changed {
            self.show_selected(page, cx);
        }
    }

    /// Меняет список, зная высоту его места.
    fn edit_history_list(
        &mut self,
        page: &PathBuf,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut List, Rows, Instant),
    ) {
        let Some(layout) = self.history_layout(page, &cx.views()) else {
            return;
        };
        let row = with_measuring_pen(cx.style(), cx.fonts(), commit_row_height);
        let now = cx.now;
        self.edit_history(page, cx, |history| {
            let rows = Rows::PartialLast {
                count: history.rows.len(),
                page: layout.list.height as f64 / row as f64,
            };
            edit(&mut history.list, rows, now);
        });
    }

    fn history_layout(&self, page: &PathBuf, views: &ViewReader) -> Option<HistoryLayout> {
        self.parts(page, views)?.history.map(|(layout, _)| layout)
    }

    pub(super) fn history_action(&mut self, page: &PathBuf, action: KeyAction, cx: &mut Cx<Self>) {
        match action {
            KeyAction::ListUp | KeyAction::ListDown => {
                let mut row = None;
                self.edit_history_list(page, cx, |list, rows, _| {
                    row = list.step(action, rows, false, |_| false);
                });
                if let Some(row) = row {
                    self.select_row(page, row, cx);
                }
            }
            KeyAction::ListAccept => self.open_commit(page, cx),
            KeyAction::GitOpenFile => {
                let history = self.comparison.get(page).and_then(|it| it.history.as_ref());
                if let Some(history) = history {
                    cx.send(TextsMsg::Open {
                        path: history.subject.file.clone(),
                        at: None,
                        params: OpenParams {
                            show: true,
                            ..OpenParams::default()
                        },
                    });
                }
            }
            _ => {
                let target = page.clone();
                self.edit_search(page, cx, |field, cx| {
                    let paste = move |text| DiffsMsg::HistoryPasted(target.clone(), text);

                    field.act_with_clipboard(action, paste, cx)
                });
            }
        }
    }

    /// Правит поле поиска; если набранное изменилось, список составляется заново.
    pub(super) fn edit_search(
        &mut self,
        page: &PathBuf,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut Field, &mut Cx<Self>) -> FieldOutcome,
    ) {
        let history = (self.comparison.get_mut(page, cx)).and_then(|it| it.history.as_mut());
        let Some(history) = history else {
            return;
        };
        let old_text = history.field.text().to_owned();
        let old_commit = history.selected().map(|it| it.commit.hash.clone());
        edit(&mut history.field, cx);
        if history.field.text() == old_text {
            return;
        }
        history.filter();
        history.list = List::new(0);
        if history.selected().map(|it| &it.commit.hash) != old_commit.as_ref() {
            self.show_selected(page, cx);
        }
    }

    pub(super) fn history_pasted(
        &mut self,
        page: &PathBuf,
        clipboard: ClipboardRead,
        cx: &mut Cx<Self>,
    ) {
        match clipboard {
            Ok(Some(clip)) => self.edit_search(page, cx, |field, _| {
                field.paste(&clip.text);

                FieldOutcome::Edited
            }),
            Ok(None) => {}
            Err(error) => cx.tell_failure(UiText::Paste, error.of(UiText::Clipboard)),
        }
    }

    /// Вызывает `apply` с полем поиска и точкой в нём.
    pub(super) fn with_search_at(
        &mut self,
        page: &PathBuf,
        at: Point,
        cx: &mut Cx<Self>,
        apply: impl FnOnce(
            &mut Field,
            (f64, FieldLayout),
            (&pepe_ui::draw::Fonts, pepe_ui::draw::Scale),
        ),
    ) {
        let place = (self.parts(page, &cx.views())).and_then(|parts| parts.history);
        let Some((layout, area)) = place else {
            return;
        };
        let field = with_measuring_pen(cx.style(), cx.fonts(), |pen| layout.field(pen));
        let (fonts, scale) = (cx.fonts(), cx.style().scale);
        let x = at.x - area.left as f64;
        self.edit_history(page, cx, |history| {
            apply(&mut history.field, (x, field), (fonts, scale));
        });
    }

    pub(super) fn history_press(
        &mut self,
        page: &PathBuf,
        (spot, at, clicks): (HistorySpot, Point, usize),
        cx: &mut Cx<Self>,
    ) {
        match spot {
            HistorySpot::File | HistorySpot::Lines => {
                let is_of_lines = spot == HistorySpot::Lines;
                let mut is_changed = false;
                self.edit_history(page, cx, |history| {
                    is_changed = history.is_of_lines != is_of_lines;
                    history.is_of_lines = is_of_lines;
                    if is_changed {
                        (history.commits, history.error) = (None, None);
                        history.rows.clear();
                    }
                });
                if is_changed {
                    self.ask_commits(page, cx);
                }
            }
            HistorySpot::Field => {
                let modifiers = cx.read::<HeldModifiers>(&());
                let is_shift_held = modifiers.is_some_and(|it| it.has(Mods::SHIFT));
                self.with_search_at(page, at, cx, |field, pointer, fonts| {
                    field.press(pointer, (clicks, is_shift_held), fonts);
                });
                cx.capture_pointer(crate::exec::input::PointerCapture::FieldSelection);
            }
            HistorySpot::Commit(row) => {
                self.select_row(page, row, cx);
                if clicks == 2 {
                    self.open_commit(page, cx);
                }
            }
        }
    }

    pub(super) fn history_wheel(
        &mut self,
        page: &PathBuf,
        wheel: (MouseScrollDelta, TouchPhase),
        cx: &mut Cx<Self>,
    ) {
        let row = with_measuring_pen(cx.style(), cx.fonts(), commit_row_height);
        self.edit_history_list(page, cx, |list, rows, now| {
            list.wheel(wheel, row as f64, rows, now);
        });
    }

    /// "Открыть коммит": все его изменения во вкладке "Сравнение", начиная с этого файла.
    pub(super) fn open_commit(&mut self, page: &PathBuf, cx: &mut Cx<Self>) {
        let history = self.comparison.get(page).and_then(|it| it.history.as_ref());
        if let Some(commit) = history.and_then(History::selected).cloned() {
            self.show_commit(&commit, cx);
        }
    }

    fn show_commit(&mut self, selected: &FileCommit, cx: &mut Cx<Self>) {
        let request = CompareRequest {
            source: source_of(selected),
            file: Some(ComparedFile {
                path: selected.path.clone(),
                original: selected.old_path.clone(),
                status: GitStatus::Modified,
            }),
            start_at: StartAt::First,
            keeps_focus: false,
        };
        self.compare(request, cx);
    }

    /// Меню коммита строки `row`.
    pub(super) fn open_commit_menu(
        &mut self,
        page: &PathBuf,
        (row, at): (usize, Point),
        cx: &mut Cx<Self>,
    ) {
        self.select_row(page, row, cx);
        let history = self.comparison.get(page).and_then(|it| it.history.as_ref());
        let Some(commit) = history.and_then(History::selected).map(|it| &it.commit) else {
            return;
        };
        // Отменить без следа можно только последний коммит. У открытого запроса сравнивают не с ним,
        // а с веткой, в которую запрос идёт.
        let is_last = cx
            .read::<ComparedCommit>(&())
            .is_some_and(|it| !it.is_review && it.commit == commit.hash);
        let all = [
            (CommitMenuItem::Open, UiText::OpenCommit, Icon::External),
            (CommitMenuItem::CopyHash, UiText::CopyHash, Icon::Copy),
            (CommitMenuItem::Pick, UiText::PickCommit, Icon::Commit),
            (
                CommitMenuItem::Revert,
                UiText::RevertCommit,
                Icon::RotateCcw,
            ),
            (CommitMenuItem::Undo, UiText::UndoCommitItem, Icon::Undo),
        ];
        let offered_items =
            (all.into_iter()).filter(|(kind, ..)| is_last || *kind != CommitMenuItem::Undo);
        let (kinds, items): (Vec<CommitMenuItem>, Vec<Item>) = offered_items
            .map(|(kind, label, icon)| {
                let item = Item {
                    text: t(label).into(),
                    icon: Some(ItemIcon::Action(icon)),
                    key: (kind == CommitMenuItem::Open).then_some(KeyAction::ListAccept),
                    ..Item::default()
                };

                (kind, item)
            })
            .unzip();
        let request = MenuRequest {
            cause: None,
            anchor: Anchor::Point(at),
            items,
            two_line_rows: false,
            locations_header: None,
        };
        let (page, hash) = (page.clone(), commit.hash.clone());
        cx.ask::<Popup>(PopupRequest::Menu(request), COMMIT_MENU, move |reply| {
            let chosen_item = match reply {
                Reply::Answered(PopupAnswer::Item { item, .. }) => kinds.get(item).copied(),
                _ => None,
            };

            DiffsMsg::CommitMenuChosen(page.clone(), hash.clone(), chosen_item)
        });
    }

    pub(super) fn commit_menu_chosen(
        &mut self,
        page: &PathBuf,
        hash: String,
        chosen_item: Option<CommitMenuItem>,
        cx: &mut Cx<Self>,
    ) {
        match chosen_item {
            None => {}
            Some(CommitMenuItem::Open) => {
                // Пока меню открыто, история могла перечитаться, и в строке уже другой коммит.
                let history = self.comparison.get(page).and_then(|it| it.history.as_ref());
                let commits = history.and_then(|history| history.commits.as_ref());
                let commit = commits.and_then(|it| it.iter().find(|it| it.commit.hash == hash));
                if let Some(commit) = commit.cloned() {
                    self.show_commit(&commit, cx);
                }
            }
            Some(CommitMenuItem::CopyHash) => {
                cx.tell_done(UiText::CopyHash, Phrase::CopiedText(shown(&hash)));
                cx.copy(hash);
            }
            Some(CommitMenuItem::Pick) => cx.send(VcsMsg::PickCommit(hash)),
            Some(CommitMenuItem::Revert) => cx.send(VcsMsg::RevertCommit(hash)),
            Some(CommitMenuItem::Undo) => {
                cx.send(ChangesMsg::UndoLastCommit(hash));
            }
        }
    }
}

/// Что поменял коммит: он против прежнего.
fn source_of(commit: &FileCommit) -> ComparedSource {
    ComparedSource::Commits {
        old: commit.parent.clone(),
        new: commit.commit.hash.clone(),
    }
}
