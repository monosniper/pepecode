//! Вкладки панели в режиме MR: "Изменения MR" - дерево изменённых файлов, директории сжаты в путь,
//! и "Коммиты". Дерево всего проекта остаётся во вкладке "Файлы".

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

use pepe_lib::vcs::path::RepoPath;

use pepe_ui::{
    draw::{
        DrawList, FieldLayout, Fonts, Scale, UiStyle,
        parts::{
            CommitRow, Painter, RequestPanelRow, RowState, request_filter, request_row_heights,
        },
    },
    keys::{KeyAction, Mods},
    text::{Phrase, UiText, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Vcs,
    msg::{PanelView, VcsMsg},
    view::{ReviewedCommit, ReviewedFile},
};
use crate::{
    diffs::msg::{CompareRequest, ComparedFile, ComparedSource, DiffsMsg, StartAt},
    exec::{
        ComponentId, ComputeView, Cx, TrackingReader, ViewReader,
        input::{Button, Context, CursorIcon, HitInfo, HitSpot, Input, PointerCapture},
        view::{Area, AreaKey, AreaKind, AreaView, HeldModifiers, KeyHandling, Point, Stack},
    },
    files::{
        msg::FilesMsg,
        view::{PanelList, PanelListView, PanelTabView, TREE, panel_list_area},
    },
    panes::view::ShownFiles,
    widget::{
        concat_actions,
        field::{self, Field, FieldOutcome},
        list::{List, Rows},
        with_measuring_pen,
    },
};

pub(super) const PANEL: AreaKey = panel_list_area(ComponentId::Vcs);

/// Если файлов больше, директории сначала свёрнуты, а над ними стоит фильтр по пути.
const MANY_FILES: usize = 50;

const LIST_ACTIONS: &[KeyAction] = &[
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::CommonCancel,
];
const ACTIONS: &[KeyAction] =
    &concat_actions::<{ LIST_ACTIONS.len() + field::ACTS.len() }>(&[LIST_ACTIONS, field::ACTS]);

/// Строка дерева: директория или файл с этим номером.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Folder(RepoPath, usize),
    File(usize),
}

pub(super) struct RequestPanel {
    /// Какая по счёту панель открыта: вставка в поиск прежней новой не достаётся.
    number: u64,
    view: PanelView,
    rows: Vec<Row>,
    list: List,
    filter: Field,
    has_filter: bool,
    /// Вкладку открыли сами: клавиши переходят в неё.
    takes_focus: bool,
    /// Сколько файлов в запросе и сколько коммитов.
    count: usize,
}

/// Номера файлов по директориям: в этом порядке их показывает дерево и обходит F7.
pub(super) fn file_order(files: &[ReviewedFile]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..files.len()).collect();
    order.sort_by_cached_key(|&index| {
        let path = &files[index].file.path;

        (path.parent(), path.clone())
    });

    order
}

fn rows(files: &[ReviewedFile], collapsed: &BTreeSet<RepoPath>, query: &str) -> Vec<Row> {
    let query = query.trim().trim_start_matches('*').to_lowercase();
    let is_shown = |index: &usize| {
        let path = files[*index].file.path.shown().text;

        query.is_empty() || path.to_lowercase().contains(&query)
    };
    let mut folders: BTreeMap<Option<RepoPath>, Vec<usize>> = BTreeMap::new();
    for index in file_order(files).into_iter().filter(is_shown) {
        let folder = files[index].file.path.parent();
        folders.entry(folder).or_default().push(index);
    }
    let rows = folders.into_iter().flat_map(|(folder, files)| {
        // Файлы корня стоят без директории, а найденное видно и в свёрнутой.
        let is_collapsed = folder.as_ref().is_some_and(|it| collapsed.contains(it));
        let is_open = !query.is_empty() || !is_collapsed;
        let header = folder.map(|folder| Row::Folder(folder, files.len()));
        let files = files.into_iter().filter(move |_| is_open).map(Row::File);

        header.into_iter().chain(files)
    });

    rows.collect()
}

impl ComputeView<PanelList> for RequestPanel {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PanelListView {
        PanelListView {
            label: match self.view {
                PanelView::Files => UiText::RequestChanges,
                PanelView::Commits => UiText::RequestCommits,
            },
            count: self.count,
        }
    }
}

impl ComputeView<Area> for RequestPanel {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: match self.has_filter {
                    true => Context::Prompt,
                    false => Context::Tree,
                },
                accepts_text: self.has_filter,
                sees_unhandled: false,
            }),
            takes_focus: self.takes_focus,
            actions: match self.has_filter {
                true => ACTIONS,
                false => LIST_ACTIONS,
            },
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl RequestPanel {
    fn row_count(&self) -> usize {
        match self.view {
            PanelView::Files => self.rows.len(),
            PanelView::Commits => self.count,
        }
    }

    fn row_height(&self, painter: &Painter) -> usize {
        let (file, commit) = request_row_heights(painter);

        match self.view {
            PanelView::Files => file,
            PanelView::Commits => commit,
        }
    }

    /// Поле фильтра и верх списка в месте шириной `width`.
    fn filter_layout(&self, painter: &Painter, width: usize) -> (Option<FieldLayout>, usize) {
        match self.has_filter {
            true => {
                let (layout, height) = request_filter(painter, width);

                (Some(layout), height)
            }
            false => (None, 0),
        }
    }

    /// Высота строки и верх и высота списка в месте размером `size`.
    fn list_size(&self, painter: &Painter, size: (usize, usize)) -> (usize, usize, usize) {
        let top = self.filter_layout(painter, size.0).1;

        (self.row_height(painter), top, size.1.saturating_sub(top))
    }
}

impl Vcs {
    /// Вкладки панели видны, пока открыт запрос.
    pub(super) fn publish_request_tabs(&mut self, cx: &mut Cx<Self>) {
        let tabs = self.review().map(|review| {
            [
                (
                    UiText::RequestChanges,
                    review.files.len(),
                    KeyAction::GitChanges,
                ),
                (
                    UiText::RequestCommits,
                    review.commits.len(),
                    KeyAction::GitRequestCommits,
                ),
            ]
            .map(|(label, count, act)| PanelTabView { label, count, act })
            .to_vec()
        });
        match tabs {
            Some(tabs) if self.request_tabs.get(&()).map(|it| &it.0) != Some(&tabs) => {
                _ = self.request_tabs.insert((), super::RequestTabs(tabs), cx);
            }
            Some(_) => {}
            None => _ = self.request_tabs.remove(&(), cx),
        }
    }

    /// Показывает вкладку `view`; открытую с клавишами в ней закрывает.
    pub(super) fn toggle_request_panel(&mut self, view: PanelView, cx: &mut Cx<Self>) {
        let is_shown = self
            .request_panel
            .get(&())
            .is_some_and(|panel| panel.view == view);
        let has_focus = (cx.read::<Stack>(&())).is_some_and(|stack| stack.focused_area == PANEL);
        match is_shown && has_focus {
            true => _ = self.request_panel.remove(&(), cx),
            false => {
                self.show_request_panel(view, true, cx);
                cx.send(FilesMsg::RaiseList(ComponentId::Vcs));
                cx.focus(PANEL);
            }
        }
    }

    pub(super) fn show_request_panel(
        &mut self,
        view: PanelView,
        takes_focus: bool,
        cx: &mut Cx<Self>,
    ) {
        self.insert_request_panel(view, takes_focus, cx);
        self.select_shown_file(cx);
    }

    /// Показывает вкладку такой, какой её оставили: директория показанного файла `shown_name`
    /// остаётся свёрнутой, а файл не из запроса панели не закрывает.
    pub(super) fn restore_request_panel(
        &mut self,
        view: PanelView,
        shown_name: Option<RepoPath>,
        cx: &mut Cx<Self>,
    ) {
        self.insert_request_panel(view, false, cx);
        // Вкладки сеанса встают по одной, и до нужной видны другие.
        let shown_path = cx.read::<ShownFiles>(&()).and_then(|it| it.active());
        let shown_path = shown_path.and_then(|path| self.name_in_request(path));
        let is_shown = |name: &RepoPath| shown_path.as_ref() == Some(name);
        self.awaited_file = shown_name.clone().filter(|name| !is_shown(name));
        let is_listed = |name: &RepoPath| {
            self.review().is_some_and(|review| {
                let is_known = review.files.iter().any(|it| it.file.path == *name);

                is_known && !review.is_collapsed(name.parent().as_ref())
            })
        };
        match shown_name {
            Some(name) if !is_listed(&name) => self.followed_file = Some(name),
            _ => self.select_shown_file(cx),
        }
    }

    fn insert_request_panel(&mut self, view: PanelView, takes_focus: bool, cx: &mut Cx<Self>) {
        let Some(review) = self.review() else {
            return;
        };
        let is_large = review.files.len() > MANY_FILES;
        let panel = RequestPanel {
            number: self.opened_count + 1,
            view,
            rows: Vec::new(),
            list: List::new(0),
            filter: Field::new(""),
            has_filter: is_large && view == PanelView::Files,
            takes_focus,
            count: match view {
                PanelView::Files => review.files.len(),
                PanelView::Commits => review.commits.len(),
            },
        };
        if view == PanelView::Files && review.collapsed_folders.is_none() {
            let folders = review.files.iter().filter(|_| is_large);
            let folders = folders.filter_map(|it| it.file.path.parent());
            let folders = folders.collect();
            if let Some(review) = self.review.get_mut(&(), cx) {
                review.collapsed_folders = Some(folders);
            }
        }
        self.opened_count += 1;
        self.request_panel.insert((), panel, cx);
        self.update_panel_rows(cx);
    }

    /// Составляет строки заново.
    pub(super) fn update_panel_rows(&mut self, cx: &mut Cx<Self>) {
        let Some(review) = self.review() else {
            return;
        };
        let (files, commit_count) = (review.files.clone(), review.commits.len());
        let collapsed_folders = review.collapsed_folders.clone().unwrap_or_default();
        if let Some(panel) = self.request_panel.get_mut(&(), cx) {
            panel.count = match panel.view {
                PanelView::Files => files.len(),
                PanelView::Commits => commit_count,
            };
            panel.rows = match panel.view {
                PanelView::Files => rows(&files, &collapsed_folders, panel.filter.text()),
                PanelView::Commits => Vec::new(),
            };
            let last = panel.row_count().saturating_sub(1);
            if panel.list.selected() > last {
                panel.list = List::new(last);
            }
        }
    }

    /// Показан другой файл. Файла не из запроса во вкладке "Изменения MR" нет: панель возвращается к
    /// дереву проекта.
    pub(super) fn follow_shown_file(&mut self, cx: &mut Cx<Self>) {
        let shown_path = cx.read::<ShownFiles>(&()).and_then(|it| it.active());
        let name = shown_path.and_then(|path| self.name_in_request(path));
        if self.awaited_file.is_some() && self.awaited_file != name {
            return;
        }
        self.awaited_file = None;
        if self.followed_file == name {
            return;
        }
        self.followed_file.clone_from(&name);
        let Some(name) = name else {
            return;
        };
        let is_changed =
            |review: &super::Review| (review.files.iter()).any(|it| it.file.path == name);
        let shows_files =
            (self.request_panel.get(&())).is_some_and(|it| it.view == PanelView::Files);
        match self.review().is_some_and(is_changed) {
            true => self.select_shown_file(cx),
            false if shows_files => _ = self.request_panel.remove(&(), cx),
            false => {}
        }
    }

    /// Выбирает показанный файл во вкладке "Изменения MR".
    pub(super) fn select_shown_file(&mut self, cx: &mut Cx<Self>) {
        let shown_path = cx
            .read::<ShownFiles>(&())
            .and_then(|it| it.active())
            .cloned();
        let (Some(review), Some(panel), Some(path)) =
            (self.review(), self.request_panel.get(&()), shown_path)
        else {
            return;
        };
        let name = self.name_in_request(&path);
        let Some(name) = name.filter(|_| panel.view == PanelView::Files) else {
            return;
        };
        let Some(file) = review.files.iter().position(|it| it.file.path == name) else {
            return;
        };
        let folder = (name.parent()).filter(|folder| review.is_collapsed(Some(folder)));
        if let Some(folder) = folder {
            self.toggle_folder(folder, cx);
        }
        let panel = self.request_panel.get(&());
        let row = panel.and_then(|it| it.rows.iter().position(|row| *row == Row::File(file)));
        if let Some(row) = row {
            self.edit_panel_list(cx, |list, rows, now| list.select(row, rows, now));
        }
    }

    fn edit_panel_list(&mut self, cx: &mut Cx<Self>, edit: impl FnOnce(&mut List, Rows, Instant)) {
        let Some(panel) = self.request_panel.get(&()) else {
            return;
        };
        // Списка, который только что показали, ещё нет в окне: он встанет на место дерева.
        let place = cx.views().place(&PANEL).or(cx.views().place(&TREE));
        let area = place.map_or_else(Default::default, |it| it.1.rect.area());
        let (row, _, height) = with_measuring_pen(cx.style(), cx.fonts(), |painter| {
            panel.list_size(painter, (area.width, area.height))
        });
        let (rows, now) = (
            Rows::PartialLast {
                count: panel.row_count(),
                page: height as f64 / row as f64,
            },
            cx.now,
        );
        if let Some(panel) = self.request_panel.get_mut(&(), cx) {
            edit(&mut panel.list, rows, now);
        }
    }

    /// Сравнивает два коммита во вкладке "Сравнение".
    pub(super) fn compare_commits(
        (old, new): (Option<String>, String),
        file: Option<ComparedFile>,
        cx: &mut Cx<Self>,
    ) {
        cx.send(DiffsMsg::Compare(CompareRequest {
            source: ComparedSource::Commits { old, new },
            file,
            start_at: StartAt::First,
            keeps_focus: false,
        }));
    }

    /// Enter и щелчок: сворачивает директорию, открывает файл или изменения коммита.
    fn open_panel_row(&mut self, is_aside: bool, cx: &mut Cx<Self>) {
        let (Some(panel), Some(review)) = (self.request_panel.get(&()), self.review()) else {
            return;
        };
        let selected = panel.list.selected();
        if panel.view == PanelView::Commits {
            let commit = review.commits.get(selected).map(|it| &it.commit);
            if let Some(commit) = commit {
                let commits = (commit.parent.clone(), commit.commit.hash.clone());
                Self::compare_commits(commits, None, cx);
            }
            return;
        }
        match panel.rows.get(selected).cloned() {
            Some(Row::File(file)) => {
                let file = review.files[file].clone();
                self.open_reviewed_file(&file, is_aside, cx);
            }
            Some(Row::Folder(folder, _)) => {
                self.toggle_folder(folder, cx);
            }
            None => {}
        }
    }

    /// Сворачивает развёрнутую директорию списка и разворачивает свёрнутую.
    fn toggle_folder(&mut self, folder: RepoPath, cx: &mut Cx<Self>) {
        if let Some(review) = self.review.get_mut(&(), cx) {
            let collapsed_folders = review.collapsed_folders.get_or_insert_default();
            if !collapsed_folders.remove(&folder) {
                collapsed_folders.insert(folder);
            }
        }
        self.update_panel_rows(cx);
    }

    fn edit_filter(
        &mut self,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut Field, &mut Cx<Self>) -> FieldOutcome,
    ) {
        let Some(panel) = self.request_panel.get_mut(&(), cx) else {
            return;
        };
        let old_text = panel.filter.text().to_owned();
        edit(&mut panel.filter, cx);
        if panel.filter.text() != old_text {
            panel.list = List::new(0);
            self.update_panel_rows(cx);
        }
    }

    pub(super) fn filter_pasted(&mut self, number: u64, text: &str, cx: &mut Cx<Self>) {
        if self
            .request_panel
            .get(&())
            .is_none_or(|panel| panel.number != number)
        {
            return;
        }
        self.edit_filter(cx, |field, _| {
            field.paste(text);

            FieldOutcome::Edited
        });
    }

    pub(super) fn panel_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(KeyAction::CommonCancel, _) => {
                let has_text = (self.request_panel.get(&()))
                    .is_some_and(|panel| !panel.filter.text().is_empty());
                match has_text {
                    true => self.edit_filter(cx, |field, _| {
                        field.set("");

                        FieldOutcome::Edited
                    }),
                    false => _ = self.request_panel.remove(&(), cx),
                }
            }
            Input::Action(action @ (KeyAction::ListAccept | KeyAction::ListOpenAside), _) => {
                self.open_panel_row(action == KeyAction::ListOpenAside, cx);
            }
            Input::Action(action, _) => {
                let mut is_taken = false;
                self.edit_panel_list(cx, |list, rows, now| {
                    if let Some(row) = list.step(action, rows, false, |_| false) {
                        is_taken = true;
                        list.select(row, rows, now);
                    }
                });
                if !is_taken {
                    let number = self.request_panel.get(&()).map_or(0, |panel| panel.number);
                    self.edit_filter(cx, |field, cx| {
                        let on_paste = move |clipboard| VcsMsg::FilterPasted(number, clipboard);

                        field.act_with_clipboard(action, on_paste, cx)
                    });
                }
            }
            Input::Text(text) => self.edit_filter(cx, |field, _| field.insert_typed(&text)),
            Input::Pointer {
                button: Button::Left,
                spot: HitSpot::Row(row),
                ..
            } => {
                let is_aside =
                    (cx.views()).are_modifiers_held(pepe_lib::keymap::Gesture::Aside.mods());
                if let Some(panel) = self.request_panel.get_mut(&(), cx) {
                    panel.list.select_without_scroll(row);
                }
                self.open_panel_row(is_aside, cx);
            }
            Input::Pointer {
                at,
                button: Button::Left,
                spot: HitSpot::RequestFilter,
                clicks,
            } => {
                let modifiers = cx.read::<HeldModifiers>(&());
                let is_shift_held = modifiers.is_some_and(|it| it.has(Mods::SHIFT));
                self.with_filter(at, cx, |field, pointer, fonts| {
                    field.press(pointer, (clicks, is_shift_held), fonts);
                });
                cx.capture_pointer(PointerCapture::FieldSelection);
            }
            Input::Drag {
                at,
                spot: HitSpot::RequestFilter,
                ..
            } => self.with_filter(at, cx, Field::drag_selection),
            Input::Wheel { delta, phase, .. } => self.panel_wheel((delta, phase), cx),
            _ => {}
        }
    }

    /// Вызывает `apply` с полем фильтра, точкой `at` в нём и шрифтами.
    fn with_filter(
        &mut self,
        at: Point,
        cx: &mut Cx<Self>,
        apply: impl FnOnce(&mut Field, (f64, FieldLayout), (&Fonts, Scale)),
    ) {
        let Some((panel, (_, place))) = (self.request_panel.get(&())).zip(cx.views().place(&PANEL))
        else {
            return;
        };
        let (left, width) = (place.rect.x, place.rect.area().width);
        let layout = with_measuring_pen(cx.style(), cx.fonts(), |painter| {
            panel.filter_layout(painter, width).0
        });
        let (fonts, scale) = (cx.fonts(), cx.style().scale);
        if let Some((panel, layout)) = self.request_panel.get_mut(&(), cx).zip(layout) {
            apply(&mut panel.filter, (at.x - left, layout), (fonts, scale));
        }
    }

    pub(super) fn panel_wheel(&mut self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        let Some(panel) = self.request_panel.get(&()) else {
            return;
        };
        let row = with_measuring_pen(cx.style(), cx.fonts(), |painter| panel.row_height(painter));
        self.edit_panel_list(cx, |list, rows, now| {
            list.wheel(wheel, row as f64, rows, now)
        });
    }

    pub(super) fn panel_hit_test(&self, at: Point, now: Instant, views: &ViewReader) -> HitInfo {
        let place = self.request_panel.get(&()).zip(views.place(&PANEL));
        let Some((panel, (_, place))) = place else {
            return HitInfo::default();
        };
        let area = place.rect.area();
        let ((row, top, height), filter) =
            with_measuring_pen(views.style(), views.fonts(), |painter| {
                let filter = panel.filter_layout(painter, area.width).0;

                (panel.list_size(painter, (area.width, area.height)), filter)
            });
        let y = at.y - place.rect.y;
        if filter.is_some_and(|filter| filter.rect.contains((at.x - place.rect.x, y))) {
            return HitInfo {
                spot: HitSpot::RequestFilter,
                cursor_icon: CursorIcon::Text,
                ..HitInfo::default()
            };
        }
        if y < top as f64 {
            return HitInfo::default();
        }
        let count = panel.row_count();

        match (panel.list).row_at(y - top as f64, (row, height), count, now) {
            Some(row) => HitInfo {
                spot: HitSpot::Row(row),
                cursor_icon: CursorIcon::Pointer,
                click_group: (1, row),
                ..HitInfo::default()
            },
            None => HitInfo::default(),
        }
    }

    pub(super) fn panel_paint(
        &self,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let panel = self.request_panel.get(&()).zip(self.review());
        let Some(((panel, review), (_, place))) = panel.zip(views.place(&PANEL)) else {
            return;
        };
        let hovered = match views.hovered_spot(&PANEL) {
            Some(HitSpot::Row(row)) => Some(row),
            _ => None,
        };
        let has_focus = views
            .read::<Stack>(&())
            .is_some_and(|it| it.focused_area == PANEL);
        let fonts = views.fonts();
        let mut painter = Painter { out, style, fonts };
        let area = place.rect.area();
        painter.part(area, |painter| {
            let width = area.width;
            let chrome = style.theme.chrome;
            painter
                .out
                .fill((0.0, width as f32), 0, area.height, chrome);
            let (row_height, top, height) = panel.list_size(painter, (width, area.height));
            if panel.has_filter {
                painter.request_filter(width, panel.filter.input(), has_focus);
            }
            let list = pepe_ui::draw::PixelRect {
                left: 0,
                top,
                width,
                height,
            };
            let is_large = review.files.len() > MANY_FILES;
            painter.viewport(list, |painter| {
                for (row, top) in (panel.list).visible((row_height, height), panel.row_count(), now)
                {
                    let is_selected = panel.list.selected() == row;
                    let is_hovered = hovered == Some(row);
                    if let PanelView::Commits = panel.view {
                        if let Some(commit) = review.commits.get(row) {
                            let marks = (is_selected, is_hovered);
                            paint_commit(painter, commit, (width, top), marks);
                        }
                        continue;
                    }
                    let mark = match (is_selected, has_focus) {
                        (true, true) => RowState::Selected,
                        (true, false) => RowState::Shown,
                        (false, _) => RowState::Plain,
                    };
                    let count;
                    let view = match panel.rows.get(row) {
                        Some(Row::Folder(path, file_count)) => {
                            count = match is_large {
                                true => Phrase::FilesIn(*file_count).to_string(),
                                false => String::new(),
                            };

                            RequestPanelRow::Folder {
                                path: path.shown(),
                                is_open: !review.is_collapsed(Some(path)),
                                count: &count,
                            }
                        }
                        Some(Row::File(index)) => {
                            let file = &review.files[*index];

                            RequestPanelRow::File {
                                name: file.file.path.shown_parts().1,
                                status: file.file.status,
                                lines: file.lines,
                            }
                        }
                        None => continue,
                    };
                    painter.request_file(&view, (width, top), (mark, is_hovered));
                }
                if panel.row_count() == 0 {
                    let row = ((0.0, width as f32), 0, row_height);
                    painter.list_empty(row, t(UiText::NothingFound));
                }
            });
        });
    }

    pub(super) fn panel_deadline(&self, now: Instant) -> Option<Instant> {
        self.request_panel.get(&())?.list.animation_end(now)
    }
}

fn paint_commit(
    painter: &mut Painter,
    commit: &ReviewedCommit,
    place: (usize, i32),
    marks: (bool, bool),
) {
    let ReviewedCommit { commit, lines } = commit;
    let detail = format!("{} · {}", commit.commit.author, commit.date);
    let row = CommitRow {
        hash: &commit.commit.short_hash,
        subject: &commit.commit.subject,
        detail: &detail,
    };
    painter.request_commit((&row, *lines), place, marks);
}
