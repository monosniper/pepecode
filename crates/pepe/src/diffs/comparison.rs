//! Содержимое вкладки "Сравнение": чтение версий, их сопоставление, строки и переход по
//! изменениям.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{
    Buffer, Command, Snapshot,
    diff::{self, ExpandedLines, LineChange, Lines},
    visible_path,
};
use pepe_lib::{
    infra::{failure::Failure, panics::internal_error, process::LOCAL_TIMEOUT},
    vcs::{
        objects::{Object, ObjectRef},
        path::RepoPath,
        queries,
    },
    viewers::markdown_page::GitPage,
};
use pepe_ui::{
    blame::Blame,
    draw::{
        UiStyle,
        parts::{DiffRow, diff_row_edges, diff_rows, shown_cells},
    },
    syntax::FileHighlight,
    text::{Phrase, UiText, shown, t},
};

use super::{
    Diffs,
    history::History,
    msg::{
        CompareRequest, ComparedFile, ComparedSource, DiffsMsg, Side, StartAt, Version, Versions,
    },
};
use crate::{
    changes::view::{ChangedFiles, FilesSincePoint},
    exec::{
        Cx, Reply, ViewReader,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    highlighting::{
        Highlighting,
        msg::{FileColorsRequest, FileLineColors},
    },
    system::{GitAnswer, System},
    texts::{
        msg::{OpenParams, TextsMsg},
        view::Text,
    },
    vcs::view::{
        AuthorsColumn, CommittedBlames, CommittedFile, ComparedCommit, compared_commit_of,
        old_name_in_submodule,
    },
    widget::scroll::Scroll,
};

const PAGE: RequestSlot = RequestSlot::new("git page");
/// Вопросы о версиях: у каждой вкладки свои.
const VERSIONS: &str = "versions";
const COMPARISON: &str = "comparison";
const OLD_COLORS: &str = "old colors";
const NEW_COLORS: &str = "new colors";
const OLD_BLAMES: &str = "old blame";
const NEW_BLAMES: &str = "new blame";
const FILES: RequestSlot = RequestSlot::new("compared files");

/// Сколько строк видно вокруг строк, чью историю показывают.
const CONTEXT: usize = 2;
/// Доля высоты, на которой встаёт изменение, к которому перешли.
const CHANGE_SHARE: f64 = 0.25;

/// Открытое сравнение.
pub(super) struct Comparison {
    pub(super) source: ComparedSource,
    /// `None` - какие файлы сравнивать, ещё не известно или таких нет.
    pub(super) file: Option<ComparedFile>,
    /// Файлы, по которым ходит F7.
    pub(super) files: Arc<Vec<ComparedFile>>,
    /// Номер последнего вопроса: ответы на прежние не нужны.
    serial: u64,
    pub(super) content: Content,
    pub(super) is_split: bool,
    /// Развёрнутые строки без изменений.
    expanded_lines: ExpandedLines,
    pub(super) rows: Vec<DiffRow>,
    pub(super) edges: Vec<(f64, f64)>,
    /// Изменение, на котором стоят.
    pub(super) current: usize,
    /// Куда перейти, когда версии будут сопоставлены.
    start_at: Option<StartAt>,
    /// Верх видимой части и сдвиг вбок, в пикселях.
    pub(super) top: f64,
    pub(super) left: f64,
    pub(super) vertical: Scroll,
    /// Версии, которые сейчас сопоставляются.
    pending_versions: Option<(Snapshot, Snapshot)>,
    /// Где записаны версии: прежняя и новая. `None` - такой версии нет или она не в коммите.
    committed_files: [Option<CommittedFile>; 2],
    /// Авторы строк обеих версий.
    pub(super) blames: [CommittedBlames; 2],
    /// Показать только эти строки прежней версии и новой.
    pub(super) shown_lines: Option<(Range<usize>, Range<usize>)>,
    /// Номера показанных изменений.
    shown_changes: Range<usize>,
    /// Список коммитов слева: есть только у вкладки "История".
    pub(super) history: Option<History>,
}

/// Пути прежней и новой версии файла.
struct VersionFiles {
    old: PathBuf,
    new: PathBuf,
}

pub(super) enum Content {
    Loading,
    /// Почему сравнить нельзя.
    Note(String),
    Texts(ComparedTexts),
}

pub(super) struct ComparedTexts {
    pub(super) old: Snapshot,
    pub(super) new: Snapshot,
    pub(super) changes: Vec<LineChange>,
    pub(super) old_colors: Option<Arc<FileHighlight>>,
    pub(super) new_colors: Option<Arc<FileHighlight>>,
}

impl ComparedTexts {
    /// Число строк версий; пустая строка после последнего перевода не считается, если она есть у
    /// обеих.
    fn line_counts(&self) -> (usize, usize) {
        let (old, new) = (self.old.line_count(), self.new.line_count());
        let has_empty_end = |text: &Snapshot, count: usize| text.line(count - 1).is_empty();
        let is_trimmed = has_empty_end(&self.old, old) && has_empty_end(&self.new, new);

        match is_trimmed {
            true => (old - 1, new - 1),
            false => (old, new),
        }
    }
}

impl Comparison {
    pub(super) fn new(source: ComparedSource, file: Option<ComparedFile>) -> Self {
        Comparison {
            source,
            file,
            files: Arc::default(),
            serial: 0,
            content: Content::Loading,
            is_split: false,
            expanded_lines: ExpandedLines::default(),
            rows: Vec::new(),
            edges: Vec::new(),
            current: 0,
            start_at: None,
            top: 0.0,
            left: 0.0,
            vertical: Scroll::default(),
            pending_versions: None,
            committed_files: [None, None],
            blames: Default::default(),
            shown_lines: None,
            shown_changes: 0..0,
            history: None,
        }
    }

    /// Автор строки ряда `row`: у добавленной - из новой версии, у остальных - из прежней.
    /// Незаписанная строка - без автора.
    pub(super) fn blame(&self, row: usize) -> Option<&Arc<Blame>> {
        let (side, line) = self.committed_line(row)?;

        self.blames[side as usize].blames()?.get(line)?.as_ref()
    }

    /// Версия и номер строки ряда `row`.
    fn committed_line(&self, row: usize) -> Option<(Side, usize)> {
        match *self.rows.get(row)? {
            DiffRow::Old { line, .. } | DiffRow::Same { old: line, .. } => Some((Side::Old, line)),
            DiffRow::New { line, .. } => Some((Side::New, line)),
            DiffRow::Pair { .. } | DiffRow::Fold { .. } => None,
        }
    }

    /// Файл в коммите и номер в нём для строки ряда `row`.
    pub(super) fn committed_place(&self, row: usize) -> Option<(CommittedFile, usize)> {
        let (side, line) = self.committed_line(row)?;

        Some((self.committed_files[side as usize].clone()?, line))
    }

    /// Прежнее содержимое не относится к новому файлу.
    pub(super) fn forget_texts(&mut self) {
        (self.content, self.left) = (Content::Loading, 0.0);
        self.expanded_lines.clear();
        (self.rows, self.edges) = (Vec::new(), Vec::new());
        self.shown_changes = 0..0;
    }

    /// Номера изменений, которые задевают строки `shown_lines`.
    fn changes_in(
        (old, new): &(Range<usize>, Range<usize>),
        changes: &[LineChange],
    ) -> Range<usize> {
        let is_shared = |a: &Range<usize>, b: &Range<usize>| a.start < b.end && b.start < a.end;
        let is_shown =
            |change: &LineChange| is_shared(&change.old, old) || is_shared(&change.new, new);
        let first = changes.iter().position(is_shown);
        let last = changes.iter().rposition(is_shown);

        first
            .zip(last)
            .map_or(0..0, |(first, last)| first..last + 1)
    }

    pub(super) fn texts(&self) -> Option<&ComparedTexts> {
        match &self.content {
            Content::Texts(texts) => Some(texts),
            Content::Loading | Content::Note(_) => None,
        }
    }

    /// Ширина самой длинной строки сравниваемых текстов в ячейках.
    pub(super) fn longest_line(&self, tab_width: usize) -> usize {
        let longest = |text: &Snapshot| {
            (0..text.line_count())
                .map(|line| shown_cells(&Lines::get(text, line), tab_width))
                .max()
        };
        let texts = self.texts();

        (texts.and_then(|texts| longest(&texts.old).max(longest(&texts.new)))).unwrap_or(0)
    }

    /// Каким по счёту из показанных стоит изменение, на котором стоят.
    pub(super) fn current_index(&self) -> usize {
        self.current.saturating_sub(self.shown_changes.start)
    }

    pub(super) fn change_count(&self) -> usize {
        self.shown_changes.len()
    }

    /// Составляет строки заново: сменились версии, вид или развёрнутое.
    pub(super) fn update_rows(&mut self, style: &UiStyle) {
        (self.rows, self.shown_changes) = match &self.content {
            Content::Texts(texts) => {
                let all = 0..texts.changes.len();
                let line_filter = self.shown_lines.as_ref().map(|lines| {
                    let changes = Self::changes_in(lines, &texts.changes);

                    (lines, changes)
                });
                let line_filter = line_filter.filter(|(_, changes)| !changes.is_empty());
                let is_expanded =
                    |lines| line_filter.is_some() || self.expanded_lines.overlaps(&lines);
                let counts = texts.line_counts();
                let mut rows = diff_rows(&texts.changes, counts, self.is_split, is_expanded);
                if let Some(((_, lines), changes)) = &line_filter {
                    let nearby_lines = lines.start.saturating_sub(CONTEXT)..lines.end + CONTEXT;
                    rows.retain(|row| match row {
                        DiffRow::Same { new, .. } => nearby_lines.contains(new),
                        row => row.change().is_some_and(|change| changes.contains(&change)),
                    });
                }

                (rows, line_filter.map_or(all, |(_, changes)| changes))
            }
            Content::Loading | Content::Note(_) => (Vec::new(), 0..0),
        };
        self.edges = diff_row_edges(style, &self.rows);
    }

    pub(super) fn height(&self) -> f64 {
        self.edges.last().map_or(0.0, |edges| edges.1)
    }

    pub(super) fn max_top(&self, view_height: f64) -> f64 {
        (self.height() - view_height).max(0.0)
    }

    /// Верх изменения `change` от начала.
    fn change_top(&self, change: usize) -> Option<f64> {
        let row = (self.rows.iter()).position(|row| row.change() == Some(change))?;

        Some(self.edges[row].0)
    }

    /// Первое изменение, которое видно в окне высотой `view_height`.
    fn first_visible_change(&self, view_height: f64) -> Option<usize> {
        let rows = self.rows.iter().zip(&self.edges);
        let mut visible_rows = rows
            .skip_while(|(_, edges)| edges.1 <= self.top)
            .take_while(|(_, edges)| edges.0 < self.top + view_height);

        visible_rows.find_map(|(row, _)| row.change())
    }

    /// Видно ли изменение, на котором стоят.
    fn is_current_visible(&self, view_height: f64) -> bool {
        let mut rows = self.rows.iter().zip(&self.edges);

        rows.any(|(row, edges)| {
            row.change() == Some(self.current)
                && edges.1 > self.top
                && edges.0 < self.top + view_height
        })
    }

    /// Прокрутили мимо изменения, на котором стояли: теперь это первое из видимых.
    pub(super) fn follow_scroll(&mut self, view_height: f64) {
        if !self.is_current_visible(view_height)
            && let Some(change) = self.first_visible_change(view_height)
        {
            self.current = change;
        }
    }

    /// Переходит на изменение `change` в окне высотой `view_height`.
    pub(super) fn show_change(&mut self, change: usize, view_height: f64) {
        self.current = change;
        if let Some(top) = self.change_top(change) {
            self.vertical = Scroll::default();
            self.top = (top - view_height * CHANGE_SHARE).clamp(0.0, self.max_top(view_height));
        }
    }

    fn file_index(&self) -> Option<usize> {
        let path = &self.file.as_ref()?.path;

        self.files.iter().position(|file| file.path == *path)
    }
}

/// Версия файла `name` в коммите `commit`; `encoding` - кодировка нынешнего текста.
fn committed_version(
    system: &dyn System,
    root: &Path,
    (commit, name): (&str, &RepoPath),
    encoding: Option<pepe_core::FileEncoding>,
) -> Result<Version, Failure> {
    let object = system.git_object(root, &ObjectRef::in_commit(commit, name))?;
    let path = name.on_disk(root).unwrap_or_default();

    Ok(match object {
        Object::Bytes(bytes) => readable(Buffer::decoded(&path, &bytes, encoding)),
        Object::Missing => Version::Missing,
        Object::TooLarge => Version::Unreadable,
    })
}

fn readable(buffer: Buffer) -> Version {
    // Указатель LFS сравнивается как текст: в коммите записан такой же.
    match buffer.is_supported() || buffer.is_pointer() {
        true => Version::Text(buffer.snapshot()),
        false => Version::Unreadable,
    }
}

impl Version {
    /// Кодировка новой версии: с ней читается прежняя, потому что по нескольким буквам кодировка
    /// угадывается неверно.
    fn encoding(&self) -> Option<pepe_core::FileEncoding> {
        match self {
            Version::Text(text) => Some(text.encoding()),
            Version::Missing | Version::Unreadable => None,
        }
    }
}

/// Файл рабочей копии, который не открыт.
fn on_disk(system: &dyn System, path: &Path) -> Result<Version, Failure> {
    match system.read(path, None) {
        Ok((buffer, _)) => Ok(readable(buffer)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Version::Missing),
        Err(error) => Err(Failure::from(error).of(Phrase::OfFile(shown(visible_path(path))))),
    }
}

/// Файлы, которые отличаются в двух коммитах.
fn compared_files(
    system: &dyn System,
    root: &Path,
    (old, new): (Option<&str>, &str),
) -> Result<Vec<ComparedFile>, Failure> {
    // У первого коммита прежнего нет: он сравнивается с пустым деревом.
    let old = old.unwrap_or_else(|| queries::empty_tree(new));
    let query = queries::changes_between(old, new);
    let changes = system.ask_git(root, &query, LOCAL_TIMEOUT)?;
    let files = changes.into_iter().map(|change| ComparedFile {
        path: change.path,
        original: None,
        status: change.status,
    });

    Ok(files.collect())
}

/// Изменённые файлы рабочей копии: с последнего коммита или с точки.
fn working_files(source: &ComparedSource, cx: &Cx<Diffs>) -> Arc<Vec<ComparedFile>> {
    let files = match source {
        ComparedSource::WorkingCopy => cx.read::<ChangedFiles>(&()),
        ComparedSource::SincePoint(commit) => cx.read::<FilesSincePoint>(commit),
        ComparedSource::Commits { .. } => None,
    };

    files.cloned().unwrap_or_default()
}

impl Diffs {
    /// Открывает вкладку: сначала записывается файл её страницы.
    pub(super) fn compare(&mut self, request: CompareRequest, cx: &mut Cx<Self>) {
        let query = Query::new(WorkQueue::Reads, move |system| {
            system.write_markdown_page(GitPage::Comparison.file_name(), "")
        });
        cx.query(query.in_slot(PAGE), move |answer| {
            DiffsMsg::PageReady(request.clone(), answer)
        });
    }

    pub(super) fn page_ready(
        &mut self,
        request: CompareRequest,
        answer: Answer<Result<PathBuf, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let path = match answer {
            Answer::Cached(Ok(path)) | Answer::Fresh(Ok(path)) => path,
            Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) => {
                return cx.tell_failure(UiText::ComparisonTab, error);
            }
            Answer::Failed => return,
        };
        let known_files = working_files(&request.source, cx);
        let file = request
            .file
            .clone()
            .or_else(|| known_files.first().cloned());
        let old = self.comparison.remove(&path, cx);
        let is_split = old.as_ref().is_some_and(|old| old.is_split) || self.is_split;
        let comparison = Comparison {
            files: known_files,
            is_split,
            start_at: Some(request.start_at),
            ..Comparison::new(request.source.clone(), file)
        };
        self.comparison.insert(path.clone(), comparison, cx);
        cx.send(TextsMsg::Open {
            path: path.clone(),
            at: None,
            params: OpenParams {
                show: true,
                keep_focus: request.keeps_focus,
                cause: crate::texts::msg::JumpCause::NoHistory,
                ..OpenParams::default()
            },
        });
        if let ComparedSource::Commits { old, new } = request.source.clone() {
            self.ask_files(&path, (old, new), cx);
        }
        self.read_versions(&path, cx);
    }

    /// Вкладка "Сравнение" и её путь.
    pub(super) fn open_comparison(&self) -> Option<(&PathBuf, &Comparison)> {
        (self.comparison.iter()).find(|(_, comparison)| comparison.history.is_none())
    }

    pub(super) fn edit_comparison(
        &mut self,
        page: &PathBuf,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut Comparison),
    ) {
        if let Some(comparison) = self.comparison.get_mut(page, cx) {
            edit(comparison);
        }
    }

    /// Файл рабочей копии, который сравнивают; `None` - сравнивают коммиты.
    pub(super) fn compared_path(&self, views: &ViewReader) -> Option<PathBuf> {
        let (_, comparison) = self.open_comparison()?;
        let toplevel = &views.read::<ComparedCommit>(&())?.toplevel;

        let file = (comparison.file.as_ref()).filter(|_| comparison.source.is_working_copy())?;

        file.path.on_disk(toplevel)
    }

    fn ask_files(&self, page: &Path, (old, new): (Option<String>, String), cx: &mut Cx<Self>) {
        let Some(root) = cx.read::<ComparedCommit>(&()).map(|it| it.toplevel.clone()) else {
            return;
        };
        let source = ComparedSource::Commits {
            old: old.clone(),
            new: new.clone(),
        };
        let query = Query::new(WorkQueue::Git, move |system| {
            compared_files(system, &root, (old.as_deref(), &new))
        });
        let page = page.to_owned();
        cx.query(query.in_slot(FILES), move |answer| {
            DiffsMsg::FilesListed(page.clone(), source.clone(), answer)
        });
    }

    pub(super) fn files_listed(
        &mut self,
        page: &PathBuf,
        source: ComparedSource,
        answer: Answer<Result<Vec<ComparedFile>, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let comparison = self.comparison.get(page);
        let Some(comparison) = comparison.filter(|comparison| comparison.source == source) else {
            return;
        };
        let result = match answer {
            Answer::Cached(result) | Answer::Fresh(result) => result,
            Answer::Failed => Err(UiText::InternalError.into()),
        };
        let files = match result {
            Ok(files) => files,
            // Файл уже показан, и сравнение остаётся; без него показать нечего, кроме причины.
            Err(error) if comparison.file.is_some() => {
                return cx.tell_failure(UiText::ComparisonTab, error);
            }
            Err(error) => return self.show_note(page, error.full_text(), cx),
        };
        let first = files.first().cloned();
        let first_is_missing = first.is_none();
        let mut opens_first = false;
        self.edit_comparison(page, cx, |comparison| {
            comparison.files = Arc::new(files);
            opens_first = comparison.file.is_none();
            if opens_first {
                comparison.file = first;
            }
        });
        match opens_first {
            true if first_is_missing => {
                self.show_note(page, t(UiText::NothingToCompare).into(), cx)
            }
            true => self.read_versions(page, cx),
            false => {}
        }
    }

    /// Читает версии файла; пока их нет, остаётся прежнее.
    pub(super) fn read_versions(&mut self, page: &PathBuf, cx: &mut Cx<Self>) {
        self.request_count += 1;
        let serial = self.request_count;
        self.edit_comparison(page, cx, |comparison| comparison.serial = serial);
        let Some(compared_commit) = cx.read::<ComparedCommit>(&()) else {
            return self.show_note(page, t(UiText::NoCommitsYet).into(), cx);
        };
        let Some(comparison) = self.comparison.get(page) else {
            return;
        };
        let Some(file) = comparison.file.clone() else {
            // Файлы двух коммитов ещё не перечислены.
            if comparison.source.is_working_copy() {
                self.show_note(page, t(UiText::NothingToCompare).into(), cx);
            }
            return;
        };
        let root = compared_commit.toplevel.clone();
        let old_name = file.original.clone().unwrap_or_else(|| file.path.clone());
        let committed_file = |toplevel: &Path, commit: &str, name: &RepoPath| CommittedFile {
            toplevel: toplevel.to_owned(),
            commit: commit.to_owned(),
            name: name.clone(),
        };
        let (query, committed_files) = match comparison.source.clone() {
            ComparedSource::Commits { old, new } => {
                let committed_files = [
                    (old.as_ref()).map(|old| committed_file(&root, old, &old_name)),
                    Some(committed_file(&root, &new, &file.path)),
                ];
                let query = Query::new(WorkQueue::Git, move |system| {
                    let new = committed_version(system, &root, (&new, &file.path), None)?;
                    let old = match &old {
                        Some(old) => {
                            committed_version(system, &root, (old, &old_name), new.encoding())?
                        }
                        None => Version::Missing,
                    };

                    Ok(Versions { old, new })
                });

                (query, committed_files)
            }
            source @ (ComparedSource::WorkingCopy | ComparedSource::SincePoint(_)) => {
                let commit = match source {
                    ComparedSource::SincePoint(commit) => commit,
                    _ => compared_commit.commit.clone(),
                };
                let Some(path) = file.path.on_disk(&root) else {
                    return self.show_note(page, t(UiText::NameNotWritable).into(), cx);
                };
                // У файла подмодуля прежняя версия - в его репозитории.
                let own = compared_commit_of(&path, &cx.views());
                let own = own.filter(|own| own.toplevel != root);
                let own_name = own
                    .as_ref()
                    .and_then(|_| old_name_in_submodule(&path, &cx.views()));
                let (root, commit, old_name) = match own.zip(own_name) {
                    Some((own, name)) => (own.toplevel, own.commit, name),
                    None => (root, commit, old_name),
                };
                let text = cx.read::<Text>(&path).filter(|text| text.is_supported);
                let text = text.map(|text| text.snapshot.clone());
                let committed_files = [Some(committed_file(&root, &commit, &old_name)), None];
                let query = Query::new(WorkQueue::Git, move |system| {
                    let new = match text {
                        Some(text) => Version::Text(text),
                        None => on_disk(system, &path)?,
                    };
                    let old =
                        committed_version(system, &root, (&commit, &old_name), new.encoding())?;

                    Ok(Versions { old, new })
                });

                (query, committed_files)
            }
        };
        self.edit_comparison(page, cx, |comparison| {
            comparison.committed_files = committed_files;
        });
        let slot = RequestSlot::for_file(VERSIONS, page);
        let page = page.clone();
        cx.query(query.in_slot(slot), move |answer| {
            DiffsMsg::VersionsRead(page.clone(), serial, answer)
        });
    }

    pub(super) fn show_note(&mut self, page: &PathBuf, note: String, cx: &mut Cx<Self>) {
        let style = cx.style();
        self.edit_comparison(page, cx, |comparison| {
            comparison.content = Content::Note(note);
            comparison.update_rows(style);
        });
    }

    fn is_wanted(&self, page: &PathBuf, serial: u64) -> bool {
        (self.comparison.get(page)).is_some_and(|comparison| comparison.serial == serial)
    }

    pub(super) fn versions_read(
        &mut self,
        page: &PathBuf,
        serial: u64,
        answer: Answer<Result<Versions, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        if !self.is_wanted(page, serial) {
            return;
        }
        let versions = match answer {
            Answer::Cached(Ok(versions)) | Answer::Fresh(Ok(versions)) => versions,
            Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) => {
                return self.show_note(page, error.full_text(), cx);
            }
            Answer::Failed => return self.show_note(page, internal_error().into(), cx),
        };
        let Some(comparison) = self.comparison.get(page) else {
            return;
        };
        let file = self.version_files(comparison, &cx.views()).new;
        let empty = || Buffer::empty(&file).snapshot();
        let is_missing = [&versions.old, &versions.new].map(|it| matches!(it, Version::Missing));
        self.edit_comparison(page, cx, |comparison| {
            for (file, is_missing) in comparison.committed_files.iter_mut().zip(is_missing) {
                file.take_if(|_| is_missing);
            }
        });
        let (old, new) = match (versions.old, versions.new) {
            (Version::Unreadable, _) | (_, Version::Unreadable) => {
                return self.show_note(page, t(UiText::NotComparable).into(), cx);
            }
            (Version::Missing, Version::Missing) => {
                return self.show_note(page, t(UiText::NothingToCompare).into(), cx);
            }
            (Version::Text(old), Version::Text(new)) => (old, new),
            (Version::Text(old), Version::Missing) => (old, empty()),
            (Version::Missing, Version::Text(new)) => (empty(), new),
        };
        self.compare_texts(page, (old, new), serial, cx);
    }

    /// Где лежали бы версии сравниваемого файла: по пути узнаётся язык. У прежней он свой: при
    /// переименовании расширение бывает другим.
    fn version_files(&self, comparison: &Comparison, views: &ViewReader) -> VersionFiles {
        let toplevel = views.read::<ComparedCommit>(&()).map(|it| &*it.toplevel);
        let on_disk = |name: &RepoPath| name.on_disk(toplevel.unwrap_or(Path::new("")));
        let file = comparison.file.as_ref();
        let old_name = file.map(|file| file.original.as_ref().unwrap_or(&file.path));

        VersionFiles {
            old: old_name.and_then(on_disk).unwrap_or_default(),
            new: file
                .and_then(|file| on_disk(&file.path))
                .unwrap_or_default(),
        }
    }

    /// Сопоставляет версии в фоне; пока ответа нет, показано прежнее.
    fn compare_texts(
        &mut self,
        page: &PathBuf,
        (old, new): (Snapshot, Snapshot),
        serial: u64,
        cx: &mut Cx<Self>,
    ) {
        let versions = (old.clone(), new.clone());
        self.edit_comparison(page, cx, |comparison| {
            comparison.pending_versions = Some(versions)
        });
        let query = Query::new(WorkQueue::Highlight, move |_| {
            diff::line_changes(&old, &new)
        });
        let slot = RequestSlot::for_file(COMPARISON, page);
        let page = page.clone();
        cx.query(query.in_slot(slot), move |answer| {
            DiffsMsg::Compared(page.clone(), serial, answer)
        });
    }

    pub(super) fn store_comparison(
        &mut self,
        page: &PathBuf,
        serial: u64,
        answer: Answer<Vec<LineChange>>,
        cx: &mut Cx<Self>,
    ) {
        if !self.is_wanted(page, serial) {
            return;
        }
        let mut pending_versions = None;
        self.edit_comparison(page, cx, |comparison| {
            pending_versions = comparison.pending_versions.take()
        });
        let (Answer::Cached(changes) | Answer::Fresh(changes)) = answer else {
            return self.show_note(page, internal_error().into(), cx);
        };
        let Some((old, new)) = pending_versions else {
            return;
        };
        let style = cx.style();
        let view_height = self.view_height(page, &cx.views());
        let texts = [old.clone(), new.clone()];
        self.edit_comparison(page, cx, |comparison| {
            // Прежние цвета остаются, пока не придут новые.
            let (old_colors, new_colors) = match &comparison.content {
                Content::Texts(texts) => (texts.old_colors.clone(), texts.new_colors.clone()),
                Content::Loading | Content::Note(_) => (None, None),
            };
            comparison.content = Content::Texts(ComparedTexts {
                old,
                new,
                changes,
                old_colors,
                new_colors,
            });
            comparison.update_rows(style);
            let shown_range = comparison.shown_changes.clone();
            let last = shown_range.end.saturating_sub(1).max(shown_range.start);
            comparison.current = comparison.current.clamp(shown_range.start, last);
            comparison.top = comparison.top.min(comparison.max_top(view_height));
            let start = comparison.start_at.take().map(|start_at| match start_at {
                StartAt::First => shown_range.start,
                StartAt::Last => last,
                StartAt::Change(change) => change.clamp(shown_range.start, last),
            });
            if let Some(change) = start {
                comparison.show_change(change, view_height);
            }
        });
        self.ask_blames(page, cx);
        let max_left = self.max_left(page, cx.now, &cx.views());
        self.edit_comparison(page, cx, |comparison| {
            comparison.left = comparison.left.min(max_left);
        });
        let Some(comparison) = self.comparison.get(page) else {
            return;
        };
        let files = self.version_files(comparison, &cx.views());
        let sides = [
            (Side::Old, OLD_COLORS, files.old),
            (Side::New, NEW_COLORS, files.new),
        ];
        for ((side, slot, path), text) in sides.into_iter().zip(texts) {
            let request = FileColorsRequest {
                path,
                from_tabs: false,
                text: Some(text),
            };
            let slot = RequestSlot::for_file(slot, page);
            let page = page.clone();
            cx.ask::<Highlighting>(request, slot, move |reply| {
                DiffsMsg::Colored(page.clone(), serial, side, reply)
            });
        }
    }

    /// Спрашивает авторов строк показанных версий, если о них ещё не спрашивали: прежней - когда
    /// есть удалённые строки или включена колонка авторов, новой - только для колонки. Вкладка
    /// "История" сама показывает авторов коммитов.
    pub(super) fn ask_blames(&mut self, page: &PathBuf, cx: &mut Cx<Self>) {
        let has_column = cx.read::<AuthorsColumn>(&()).is_some();
        let comparison = self.comparison.get(page).filter(|it| it.history.is_none());
        let Some((comparison, texts)) = comparison.and_then(|it| Some((it, it.texts()?))) else {
            return;
        };
        let has_removed_lines = texts.changes.iter().any(|change| !change.old.is_empty());
        let [old_file, new_file] = comparison.committed_files.clone();
        let sides = [
            (
                Side::Old,
                OLD_BLAMES,
                old_file,
                has_column || has_removed_lines,
            ),
            (Side::New, NEW_BLAMES, new_file, has_column),
        ];
        for (side, slot, file, is_needed) in sides {
            let blames = (self.comparison.get(page)).map(|it| &it.blames[side as usize]);
            if blames.is_none_or(|it| it.is_of(file.as_ref())) {
                continue;
            }
            let file = file.filter(|_| is_needed);
            let blames = CommittedBlames::of(file.clone());
            let query = blames.query();
            self.edit_comparison(page, cx, |comparison| {
                comparison.blames[side as usize] = blames;
            });
            if let Some((query, file)) = query.zip(file) {
                let slot = RequestSlot::for_file(slot, page);
                let page = page.clone();
                cx.query(query.in_slot(slot), move |answer| {
                    DiffsMsg::Blamed(page.clone(), side, file.clone(), answer)
                });
            }
        }
    }

    pub(super) fn blames_received(
        &mut self,
        page: &PathBuf,
        side: Side,
        file: &CommittedFile,
        answer: Answer<GitAnswer>,
        cx: &mut Cx<Self>,
    ) {
        let comparison = self.comparison.get(page);
        let blames = comparison.and_then(|it| it.blames[side as usize].answered(file, answer));
        if let Some(blames) = blames {
            self.edit_comparison(page, cx, |comparison| {
                comparison.blames[side as usize] = blames;
            });
        }
    }

    /// После сброса ответы, которых ждали, не придут: авторы спрашиваются заново.
    pub(super) fn ask_lost_blames(&mut self, cx: &mut Cx<Self>) {
        let Some(page) = self.open_comparison().map(|(page, _)| page.clone()) else {
            return;
        };
        self.edit_comparison(&page, cx, |comparison| {
            for blames in &mut comparison.blames {
                if blames.blames().is_none() {
                    *blames = CommittedBlames::default();
                }
            }
        });
        self.ask_blames(&page, cx);
    }

    pub(super) fn colored(
        &mut self,
        page: &PathBuf,
        serial: u64,
        side: Side,
        reply: Reply<FileLineColors>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(colors) = reply else {
            return;
        };
        if !self.is_wanted(page, serial) {
            return;
        }
        self.edit_comparison(page, cx, |comparison| {
            if let Content::Texts(texts) = &mut comparison.content {
                match side {
                    Side::Old => texts.old_colors = colors,
                    Side::New => texts.new_colors = colors,
                }
            }
        });
    }

    /// Текст, файл на диске или коммит сменились: сравнение обновляется на том же месте.
    pub(super) fn refresh(&mut self, cx: &mut Cx<Self>) {
        let page = self.open_comparison();
        let page = page.filter(|(_, comparison)| comparison.source.is_working_copy());
        if let Some(page) = page.map(|(page, _)| page.clone()) {
            self.read_versions(&page, cx);
        }
    }

    /// Сменился список изменённых файлов рабочей копии.
    pub(super) fn files_changed(&mut self, cx: &mut Cx<Self>) {
        let page = self.open_comparison();
        let page = page.filter(|(_, comparison)| comparison.source.is_working_copy());
        let Some((page, files)) =
            page.map(|(page, comparison)| (page.clone(), working_files(&comparison.source, cx)))
        else {
            return;
        };
        self.edit_comparison(&page, cx, |comparison| comparison.files = files);
        self.refresh(cx);
    }

    /// Идёт к следующему (`step` 1) или прошлому (-1) изменению, а с последнего - к соседнему
    /// файлу.
    pub(super) fn step(&mut self, page: &PathBuf, step: isize, cx: &mut Cx<Self>) {
        let view_height = self.view_height(page, &cx.views());
        let Some(comparison) = self.comparison.get(page) else {
            return;
        };
        let target = comparison.current.checked_add_signed(step);
        if let Some(change) = target.filter(|change| comparison.shown_changes.contains(change)) {
            return self.edit_comparison(page, cx, |comparison| {
                comparison.show_change(change, view_height);
            });
        }
        let file_count = comparison.files.len() as isize;
        let next_file = match comparison.file_index() {
            Some(index) => (index as isize + step).rem_euclid(file_count),
            // Показанного файла в списке уже нет.
            None if file_count > 0 && step < 0 => file_count - 1,
            None if file_count > 0 => 0,
            None => return,
        };
        let file = comparison.files[next_file as usize].clone();
        let start_at = if step > 0 {
            StartAt::First
        } else {
            StartAt::Last
        };
        self.open_file(page, file, start_at, cx);
    }

    /// Показывает в той же вкладке другой файл.
    pub(super) fn open_file(
        &mut self,
        page: &PathBuf,
        file: ComparedFile,
        start_at: StartAt,
        cx: &mut Cx<Self>,
    ) {
        self.edit_comparison(page, cx, |comparison| {
            let file = Some(file);
            if comparison.file != file {
                comparison.forget_texts();
            }
            (comparison.file, comparison.start_at) = (file, Some(start_at));
            comparison.current = 0;
        });
        self.read_versions(page, cx);
    }

    pub(super) fn set_split(&mut self, page: &PathBuf, is_split: bool, cx: &mut Cx<Self>) {
        self.is_split = is_split;
        let (style, view_height) = (cx.style(), self.view_height(page, &cx.views()));
        self.edit_comparison(page, cx, |comparison| {
            comparison.is_split = is_split;
            comparison.left = 0.0;
            comparison.update_rows(style);
            comparison.show_change(comparison.current, view_height);
        });
    }

    /// Разворачивает строки без изменений, начиная со строки `line` прежней версии. Видимое сверху
    /// остаётся на месте.
    pub(super) fn expand(&mut self, page: &PathBuf, line: usize, cx: &mut Cx<Self>) {
        let style = cx.style();
        self.edit_comparison(page, cx, |comparison| {
            let hidden_lines = comparison.rows.iter().find_map(|row| match *row {
                DiffRow::Fold { old, count, .. } if old == line => Some(old..old + count),
                _ => None,
            });
            let Some(hidden_lines) = hidden_lines else {
                return;
            };
            comparison.expanded_lines.insert(hidden_lines);
            comparison.update_rows(style);
        });
    }

    /// Возвращает изменению `change` прежний вид. Файл, который ещё не открыт, сначала открывается:
    /// откат - обычная правка, и отменяет её Ctrl+Z.
    pub(super) fn revert(&mut self, change: usize, cx: &mut Cx<Self>) {
        let Some(path) = self.compared_path(&cx.views()) else {
            return;
        };
        let texts = self.open_comparison().and_then(|(_, it)| it.texts());
        let Some((texts, change)) =
            texts.and_then(|texts| Some((texts, texts.changes.get(change)?)))
        else {
            return;
        };
        let edit = diff::reverted(change, &texts.old, &texts.new);
        match cx.read::<Text>(&path) {
            Some(text) if text.snapshot.text() == texts.new.text() => {
                cx.send(TextsMsg::Edit {
                    path,
                    revision: text.revision(),
                    command: Command::Replace(vec![edit]),
                    reveal: false,
                });
            }
            // Текст уже другой: сравнение вот-вот обновится.
            Some(_) => {}
            None => {
                self.pending_revert = Some((path.clone(), edit, texts.new.clone()));
                cx.send(TextsMsg::Open {
                    path,
                    at: None,
                    params: OpenParams {
                        show: false,
                        keep_focus: true,
                        cause: crate::texts::msg::JumpCause::NoHistory,
                        ..OpenParams::default()
                    },
                });
            }
        }
    }

    /// Файл, открытый ради отката, прочитан: теперь его можно править.
    pub(super) fn finish_revert(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let is_awaited = (self.pending_revert.as_ref()).is_some_and(|(it, ..)| it == path);
        let Some(text) = cx.read::<Text>(path).filter(|_| is_awaited) else {
            return;
        };
        let Some((path, edit, expected)) = self.pending_revert.take() else {
            return;
        };
        if text.snapshot.text() == expected.text() {
            cx.send(TextsMsg::Edit {
                path,
                revision: text.revision(),
                command: Command::Replace(vec![edit]),
                reveal: false,
            });
        }
    }

    /// Открывает сам файл на изменении, на котором стоят.
    pub(super) fn open_compared_file(&mut self, cx: &mut Cx<Self>) {
        let Some(path) = self.compared_path(&cx.views()) else {
            return;
        };
        let comparison = self.open_comparison().map(|(_, comparison)| comparison);
        let change = comparison.and_then(|it| it.texts()?.changes.get(it.current));
        cx.send(TextsMsg::Open {
            path,
            at: change.map(|change| (change.line(), 0).into()),
            params: OpenParams {
                show: true,
                ..OpenParams::default()
            },
        });
    }

    /// Отменяет или возвращает правку сравниваемого файла.
    pub(super) fn undo(&mut self, command: Command, cx: &mut Cx<Self>) {
        let Some(path) = self.compared_path(&cx.views()) else {
            return;
        };
        if let Some(text) = cx.read::<Text>(&path) {
            cx.send(TextsMsg::Edit {
                path,
                revision: text.revision(),
                command,
                reveal: false,
            });
        }
    }
}
