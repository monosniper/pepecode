//! Списки под полями строки параметров: поддиректории набранного пути с недавними директориями,
//! недавние маски, дерево директорий проекта.

use std::{collections::BTreeSet, path::Path, sync::Arc, time::Instant};

use pepe_lib::{
    infra::{failure::Failure, util::name},
    search::{
        directories::{ProjectDirectories, split_typed},
        files::MAX_FILES,
        scope::{ANY_FILE, SearchScope},
    },
};
use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        parts::{
            DIRECTORY_FIELD, FinderSpot, MASK_FIELD, Painter, ScopeListFooter, ScopeListLayout,
            ScopeListView, ScopeRow, ScopeSpot, scope_row_edges,
        },
    },
    text::{Phrase, UiText, shown, t},
};

use super::{Search, msg::SearchMsg, paint, view::SCOPE_LIST};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        input::{Button, CursorIcon, HitInfo, HitSpot, Input, KeyAction, PassThrough},
        view::{Area, AreaKind, AreaView, Place, PlaceView, Point, Project, Rect},
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    panes::view::{PaneRects, ShownFiles, active_text_area},
    widget::{
        list::{List, Rows},
        with_measuring_pen,
    },
};

const DIRECTORIES: RequestSlot = RequestSlot::new("scope-dirs");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ListKind {
    /// Продолжения набранного пути и недавние директории.
    Directories,
    Tree,
    Masks,
}

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Title(String),
    Separator,
    Note(UiText),
    Directory {
        /// Показанный путь: у продолжения набранного - со `/` в конце.
        text: String,
        typed_length: usize,
        aside: String,
    },
    Mask {
        text: String,
        /// Подпись справа.
        aside: Option<UiText>,
        is_current: bool,
    },
    Node {
        path: String,
        name: String,
        depth: usize,
        is_open: Option<bool>,
    },
}

impl Row {
    fn view(&self) -> ScopeRow<'_> {
        match self {
            Row::Title(title) => ScopeRow::Title(title),
            Row::Separator => ScopeRow::Separator,
            Row::Note(note) => ScopeRow::Note(t(*note)),
            Row::Directory {
                text,
                typed_length,
                aside,
            } => ScopeRow::Directory {
                path: text,
                typed_length: *typed_length,
                aside,
            },
            Row::Mask {
                text,
                aside,
                is_current,
            } => ScopeRow::Mask {
                text,
                aside: aside.map_or("", t),
                is_current: *is_current,
            },
            Row::Node {
                name,
                depth,
                is_open,
                ..
            } => ScopeRow::Node {
                name,
                depth: *depth,
                is_open: *is_open,
            },
        }
    }
}

/// Открытый список.
pub(super) struct ScopeList {
    kind: ListKind,
    rows: Vec<Row>,
    list: List,
    /// Выбрана ли строка списка клавишами: без неё Enter принимает набранное.
    has_selection: bool,
    /// Раскрытые директории дерева.
    open_folders: BTreeSet<String>,
}

impl ScopeList {
    fn footer(&self) -> ScopeListFooter {
        match self.kind {
            ListKind::Directories => ScopeListFooter::Directory,
            ListKind::Tree => ScopeListFooter::Tree,
            ListKind::Masks => ScopeListFooter::Mask,
        }
    }

    fn field(&self) -> usize {
        match self.kind {
            ListKind::Directories | ListKind::Tree => DIRECTORY_FIELD,
            ListKind::Masks => MASK_FIELD,
        }
    }

    fn selected(&self) -> Option<usize> {
        self.has_selection.then(|| self.list.selected())
    }

    pub(super) fn animation_end(&self, now: Instant) -> Option<Instant> {
        self.list.animation_end(now)
    }
}

impl ComputeView<Area> for ScopeList {
    /// Клавиши берёт строка поиска: фокус остаётся в её поле. Закрывает список она же.
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Overlay {
            closes_on_outside_click: false,
            click_through: true,
        })
    }
}

impl ComputeView<Place> for ScopeList {
    /// Место отведено на всю область окошка, а мимо самого списка указатель проходит дальше.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        views.read::<PaneRects>(&());
        views.read::<ShownFiles>(&());

        Rect::from(active_text_area(&views.views())).into()
    }
}

/// Продолжения набранного пути `typed_text` и под ними недавние директории, кроме выбранной `chosen`
/// и тех, что уже стоят среди продолжений.
fn directory_rows(
    directories: &ProjectDirectories,
    (typed_text, chosen): (&str, &Path),
    recent: &[String],
) -> Vec<Row> {
    let typed_path = typed_text.trim_start_matches('/');
    let (parent, typed_name) = split_typed(typed_path);
    let title = match parent {
        "" => t(UiText::ProjectRoot).to_owned(),
        parent => Phrase::InsideDirectory(shown(parent)).to_string(),
    };
    let mut rows = vec![Row::Title(title)];
    let completions = directories.completions(typed_path);
    if completions.is_empty() {
        rows.push(Row::Note(match typed_name {
            "" => UiText::NoSubdirectories,
            _ => UiText::NoSuchSubdirectories,
        }));
    }
    let typed_length = typed_path.chars().count();
    rows.extend(completions.iter().map(|(path, count)| Row::Directory {
        text: format!("{path}/"),
        typed_length,
        aside: Phrase::FilesIn(*count).to_string(),
    }));
    let is_shown = |path: &str| {
        completions
            .iter()
            .any(|(shown_path, _)| *shown_path == path)
    };
    let is_other = |path: &&String| Path::new(path) != chosen && !is_shown(path);
    let mut recent = recent.iter().filter(is_other).peekable();
    if recent.peek().is_some() {
        rows.push(Row::Separator);
        rows.push(Row::Title(t(UiText::Recent).into()));
    }
    rows.extend(recent.map(|path| Row::Directory {
        text: path.clone(),
        typed_length: 0,
        aside: String::new(),
    }));

    rows
}

/// Маска всех файлов и под ней недавние. `current` - действующая; `None` - в набранной ошибка.
fn mask_rows(recent: &[String], current: Option<&str>) -> Vec<Row> {
    let mut rows = vec![
        Row::Mask {
            text: ANY_FILE.into(),
            aside: Some(UiText::AllFiles),
            is_current: current == Some(ANY_FILE),
        },
        Row::Separator,
        Row::Title(t(UiText::RecentMasks).into()),
    ];
    if recent.is_empty() {
        rows.push(Row::Note(UiText::NoRecentMasks));
    }
    rows.extend(recent.iter().map(|text| Row::Mask {
        text: text.clone(),
        aside: None,
        is_current: current == Some(text),
    }));
    rows.push(Row::Separator);

    rows
}

/// Строки дерева: корень проекта `root_name` и всё, что раскрыто под ним.
fn tree_rows(
    directories: &ProjectDirectories,
    root_name: String,
    open_folders: &BTreeSet<String>,
) -> Vec<Row> {
    fn push_children(
        directories: &ProjectDirectories,
        (parent, depth): (&str, usize),
        open_folders: &BTreeSet<String>,
        rows: &mut Vec<Row>,
    ) {
        for (path, _) in directories.children(parent) {
            let is_open = open_folders.contains(path);
            let has_children = is_open || !directories.children(path).is_empty();
            rows.push(Row::Node {
                path: path.to_owned(),
                name: split_typed(path).1.to_owned(),
                depth,
                is_open: has_children.then_some(is_open),
            });
            if is_open {
                push_children(directories, (path, depth + 1), open_folders, rows);
            }
        }
    }

    let is_open = open_folders.contains("");
    let mut rows = vec![Row::Node {
        path: String::new(),
        name: root_name,
        depth: 0,
        is_open: Some(is_open),
    }];
    if is_open {
        push_children(directories, ("", 1), open_folders, &mut rows);
    }

    rows
}

impl Search {
    pub(super) fn toggle_scope_list(&mut self, kind: ListKind, cx: &mut Cx<Self>) {
        let is_open = |list: &ScopeList| list.kind == kind;
        match self.scope_list.get(&()).is_some_and(is_open) {
            true => self.close_scope_list(cx),
            false => self.open_scope_list(kind, cx),
        }
    }

    pub(super) fn close_scope_list(&mut self, cx: &mut Cx<Self>) {
        _ = self.scope_list.remove(&(), cx);
    }

    /// Открывает список `kind` вместо прежнего и читает директории проекта, если они нужны.
    pub(super) fn open_scope_list(&mut self, kind: ListKind, cx: &mut Cx<Self>) {
        let is_same = |list: &ScopeList| list.kind == kind;
        let is_open = self.scope_list.get(&()).is_some_and(is_same);
        if !is_open {
            let list = ScopeList {
                kind,
                rows: Vec::new(),
                list: List::default(),
                has_selection: false,
                open_folders: self.shown_folders(),
            };
            self.scope_list.insert((), list, cx);
            if kind != ListKind::Masks {
                self.read_directories(cx);
            }
        }
        self.update_scope_list(cx);
    }

    /// Раскрытые директории дерева при открытии: путь к выбранной.
    fn shown_folders(&self) -> BTreeSet<String> {
        let typed_path = self
            .scope_fields()
            .map_or("", |scope| scope.directory_field.text());
        let ancestors = Path::new(typed_path.trim_matches('/')).ancestors().skip(1);
        let mut folders: BTreeSet<String> = ancestors
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        folders.insert(String::new());

        folders
    }

    fn read_directories(&mut self, cx: &mut Cx<Self>) {
        let Some(root) = cx.read::<Project>(&()).cloned() else {
            return;
        };
        let project_root = root.clone();
        let scope = SearchScope {
            has_vendor: self.scope_fields().is_some_and(|scope| scope.has_vendor),
            ..SearchScope::default()
        };
        let query = Query::cancellable(WorkQueue::Search, move |system, token| {
            let files = system.list_project_files(&root, &scope, &|| token.is_needed())?;
            let paths = files.paths.iter().map(|path| path.as_path());

            Ok((Arc::new(ProjectDirectories::new(paths)), files.is_truncated))
        });
        cx.query(query.in_slot(DIRECTORIES), move |answer| {
            SearchMsg::DirectoriesListed {
                root: project_root.clone(),
                answer,
            }
        });
    }

    pub(super) fn directories_listed(
        &mut self,
        root: &Path,
        answer: Answer<Result<(Arc<ProjectDirectories>, bool), Failure>>,
        cx: &mut Cx<Self>,
    ) {
        if cx
            .read::<Project>(&())
            .is_none_or(|project| project != root)
        {
            return;
        }
        match answer {
            Answer::Fresh(Ok(listed)) | Answer::Cached(Ok(listed)) => {
                let (directories, is_truncated) = listed;
                if is_truncated {
                    cx.tell(UiText::InDirectory, Phrase::WalkLimit(MAX_FILES));
                }
                self.directories = directories;
                self.update_scope_list(cx);
            }
            Answer::Fresh(Err(error)) | Answer::Cached(Err(error)) => {
                cx.tell_failure(UiText::InDirectory, error);
            }
            Answer::Failed => {}
        }
    }

    /// Составляет строки открытого списка заново. Начатое имя сразу предлагает первую подходящую
    /// директорию, а в дереве выбранной остаётся та же.
    fn update_scope_list(&mut self, cx: &mut Cx<Self>) {
        let Some((scope, list)) = self.scope_fields().zip(self.scope_list.get(&())) else {
            return;
        };
        let typed_text = scope.directory_field.text();
        let recent = &*self.recent_scopes;
        let (rows, selected) = match list.kind {
            ListKind::Directories => {
                let rows = directory_rows(
                    &self.directories,
                    (typed_text, scope.directory()),
                    &recent.directories,
                );
                let has_name = !split_typed(typed_text).1.is_empty();
                let is_completion = matches!(rows.get(1), Some(Row::Directory { .. }));

                (rows, (has_name && is_completion).then_some(1))
            }
            ListKind::Masks => {
                let scope = scope.scope().ok();
                let mask = scope.as_ref().map(|scope| scope.mask.as_ref());
                let current = mask.map(|mask| mask.map_or(ANY_FILE, |mask| mask.text()));

                (mask_rows(&recent.masks, current), None)
            }
            ListKind::Tree => {
                let root = cx
                    .read::<Project>(&())
                    .map_or(String::new(), |root| name(root));
                let rows = tree_rows(&self.directories, root, &list.open_folders);
                let selected_path = match list.rows.get(list.list.selected()) {
                    Some(Row::Node { path, .. }) if list.has_selection => path.clone(),
                    _ => typed_text.trim_matches('/').to_owned(),
                };
                let is_selected =
                    |row: &Row| matches!(row, Row::Node { path, .. } if *path == selected_path);
                let selected = rows.iter().position(is_selected);

                (rows, selected)
            }
        };
        if let Some(list) = self.scope_list.get_mut(&(), cx) {
            (list.rows, list.has_selection) = (rows, selected.is_some());
            if list.kind != ListKind::Tree {
                list.list = List::default();
            }
        }
        if let Some(row) = selected {
            self.edit_scope_list(cx, |list, rows, now| list.select(row, rows, now));
        }
    }

    /// Меняет список, зная высоту его места.
    fn edit_scope_list(&mut self, cx: &mut Cx<Self>, edit: impl FnOnce(&mut List, Rows, Instant)) {
        let Some(layout) = self.scope_list_layout(&cx.views()) else {
            return;
        };
        let (now, style) = (cx.now, cx.style());
        let Some(list) = self.scope_list.get(&()) else {
            return;
        };
        let rows: Vec<ScopeRow> = list.rows.iter().map(Row::view).collect();
        let edges = scope_row_edges(style, &rows);
        let view = layout.list_height as f64;
        let row_height = edges.first().map_or(1.0, |(top, bottom)| bottom - top);
        let rows = Rows::Uneven {
            edges: &edges,
            page: (view / row_height.max(1.0)).floor().max(1.0) as usize,
            view,
            max_top: (layout.content_height - view).max(0.0),
        };
        if let Some(list) = self.scope_list.get_mut(&(), cx) {
            edit(&mut list.list, rows, now);
        }
    }

    /// Действие открытого списка. Возвращает, относится ли оно к нему.
    pub(super) fn run_list_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) -> bool {
        let Some(list) = self.scope_list.get(&()) else {
            return false;
        };
        let is_choice: Vec<bool> = list.rows.iter().map(|row| row.view().is_choice()).collect();
        let selected = list.selected();
        match action {
            KeyAction::CommonCancel => self.close_scope_list(cx),
            KeyAction::ListUp
            | KeyAction::ListDown
            | KeyAction::ListPageUp
            | KeyAction::ListPageDown => {
                let first = is_choice.iter().position(|is_choice| *is_choice);
                let mut target = first;
                self.edit_scope_list(cx, |list, rows, now| {
                    if selected.is_some() {
                        target = list.step(action, rows, false, |row| !is_choice[row]);
                    }
                    if let Some(row) = target {
                        list.select(row, rows, now);
                    }
                });
                if let Some(list) = self.scope_list.get_mut(&(), cx) {
                    list.has_selection = target.is_some() || selected.is_some();
                }
            }
            KeyAction::ListAccept | KeyAction::ListOpenAside | KeyAction::FindSelectFound => {
                match selected {
                    Some(row) => self.choose_row(row, cx),
                    None => return false,
                }
            }
            KeyAction::CaretLeft | KeyAction::CaretRight if list.kind == ListKind::Tree => {
                let is_expanding = action == KeyAction::CaretRight;
                if let Some(row) = selected {
                    self.fold_node(row, Some(is_expanding), cx);
                }
            }
            _ => return false,
        }

        true
    }

    /// Раскрывает или сворачивает директорию дерева; `None` - меняет на обратное. Свёрнутая при
    /// сворачивании отдаёт выбор той, в которой лежит.
    fn fold_node(&mut self, row: usize, expands: Option<bool>, cx: &mut Cx<Self>) {
        let Some(list) = self.scope_list.get_mut(&(), cx) else {
            return;
        };
        let Some(Row::Node { path, is_open, .. }) = list.rows.get(row).cloned() else {
            return;
        };
        let was_open = is_open == Some(true);
        (list.has_selection, _) = (true, list.list.select_without_scroll(row));
        match expands.unwrap_or(!was_open) {
            true if is_open.is_some() => _ = list.open_folders.insert(path),
            true => {}
            false if was_open => _ = list.open_folders.remove(&path),
            false => {
                let parent = split_typed(&path).0;
                let is_parent = |row: &Row| matches!(row, Row::Node { path, .. } if path == parent);
                if let Some(parent) = list.rows.iter().position(is_parent) {
                    list.list.select_without_scroll(parent);
                }
            }
        }
        self.update_scope_list(cx);
    }

    /// Выбирает строку `row`: список закрывается, фокус возвращается к искомому.
    fn choose_row(&mut self, row: usize, cx: &mut Cx<Self>) {
        let row = self.scope_list.get(&()).and_then(|list| list.rows.get(row));
        match row.cloned() {
            Some(Row::Directory { text: path, .. } | Row::Node { path, .. }) => {
                self.choose_directory(path.trim_end_matches('/').into(), cx);
            }
            Some(Row::Mask { text, .. }) => self.choose_mask(text, cx),
            Some(Row::Title(_) | Row::Separator | Row::Note(_)) | None => return,
        }
        self.close_scope_list(cx);
        self.focus_field(0, cx);
    }

    /// Раскладка открытого списка от угла активной панели.
    fn scope_list_layout(&self, views: &ViewReader) -> Option<ScopeListLayout> {
        let (list, (line, grep)) = (self.scope_list.get(&())?, self.grep()?);
        let area = active_text_area(views);
        let field = with_measuring_pen(views.style(), views.fonts(), |painter| {
            paint::grep_layout(painter, area, (line, grep)).field(list.field())
        })?;
        let rows: Vec<ScopeRow> = list.rows.iter().map(Row::view).collect();

        Some(ScopeListLayout::new(
            views.style(),
            field.rect,
            (&rows, list.footer()),
            area,
        ))
    }

    /// Собирает вид списка с прокруткой на `now` и передаёт его `show` вместе с раскладкой.
    fn with_scope_list<R>(
        &self,
        now: Instant,
        views: &ViewReader,
        show: impl FnOnce(&ScopeListLayout, &ScopeListView) -> R,
    ) -> Option<R> {
        let (list, layout) = (self.scope_list.get(&())?, self.scope_list_layout(views)?);
        let rows: Vec<ScopeRow> = list.rows.iter().map(Row::view).collect();
        let view = ScopeListView {
            rows: &rows,
            selected: list.selected(),
            footer: list.footer(),
            top: list.list.drawn_top(now),
        };

        Some(show(&layout, &view))
    }

    pub(super) fn scope_list_hit(
        &self,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let area = active_text_area(views);
        let point = (at.x - area.left as f64, at.y - area.top as f64);
        let is_outside = PassThrough {
            press: true,
            hover: true,
            wheel: true,
            ..PassThrough::default()
        };

        self.with_scope_list(now, views, |layout, view| {
            if !layout.rect.contains(point) {
                return HitInfo {
                    passes_through: is_outside,
                    ..HitInfo::default()
                };
            }
            let row = with_measuring_pen(views.style(), views.fonts(), |painter| {
                layout.under(painter, view, point)
            });
            let background = HitInfo {
                keeps_focus: true,
                ..HitInfo::default()
            };

            row.map_or(background.clone(), |(row, _, is_arrow)| {
                let spot = match is_arrow {
                    true => ScopeSpot::RowArrow(row),
                    false => ScopeSpot::Row(row),
                };

                HitInfo {
                    spot: HitSpot::Finder(FinderSpot::Scope(spot)),
                    cursor_icon: CursorIcon::Pointer,
                    ..background
                }
            })
        })
    }

    pub(super) fn scope_list_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Pointer {
                button: Button::Left,
                spot: HitSpot::Finder(FinderSpot::Scope(spot)),
                ..
            } => match spot {
                ScopeSpot::Row(row) => self.choose_row(row, cx),
                ScopeSpot::RowArrow(row) => self.fold_node(row, None, cx),
                _ => {}
            },
            Input::Wheel { delta, phase, .. } => {
                let line = cx.style().line() as f64;
                self.edit_scope_list(cx, |list, rows, now| {
                    list.wheel((delta, phase), line, rows, now);
                });
            }
            Input::Close => self.close_scope_list(cx),
            _ => {}
        }
    }

    pub(super) fn paint_scope_list(
        &self,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let hovered = match views.hovered_spot(&SCOPE_LIST) {
            Some(HitSpot::Finder(FinderSpot::Scope(
                ScopeSpot::Row(row) | ScopeSpot::RowArrow(row),
            ))) => Some(row),
            _ => None,
        };
        let fonts = views.fonts();
        self.with_scope_list(now, views, |layout, view| {
            Painter { out, style, fonts }.part(active_text_area(views), |painter| {
                layout.paint(painter, view, hovered);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directories() -> ProjectDirectories {
        let paths = ["app/Http/a", "app/Models/b", "config/c", "d"];

        ProjectDirectories::new(paths.map(Path::new))
    }

    #[test]
    fn tree_shows_what_is_open() {
        let rows = |open_folders: &[&str]| -> Vec<(String, usize, Option<bool>)> {
            let open_folders = open_folders.iter().map(|path| (*path).to_owned()).collect();
            let rows = tree_rows(&directories(), "проект".into(), &open_folders).into_iter();

            rows.map(|row| match row {
                Row::Node {
                    name,
                    depth,
                    is_open,
                    ..
                } => (name, depth, is_open),
                row => panic!("{row:?}"),
            })
            .collect()
        };
        assert_eq!(rows(&[]), [("проект".into(), 0, Some(false))]);
        assert_eq!(
            rows(&["", "app"]),
            [
                ("проект".into(), 0, Some(true)),
                ("app".into(), 1, Some(true)),
                ("Http".into(), 2, None),
                ("Models".into(), 2, None),
                ("config".into(), 1, None),
            ]
        );
    }

    #[test]
    fn current_directory_is_not_among_the_recent_ones() {
        let recent = ["app".to_owned(), "config".to_owned()];
        let paths = |typed_text| -> Vec<String> {
            let place = (typed_text, Path::new("app"));
            let rows = directory_rows(&directories(), place, &recent).into_iter();

            rows.filter_map(|row| match row {
                Row::Directory { text, .. } => Some(text),
                _ => None,
            })
            .collect()
        };
        assert_eq!(paths("app/"), ["app/Http/", "app/Models/", "config"]);
        assert_eq!(paths("c"), ["config/"]);
    }
}
