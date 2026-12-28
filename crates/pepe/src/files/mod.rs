//! Панель файлов: показывает дерево проекта или список другого компонента на его месте, читает
//! каталоги, хранит выбор, открывает меню. Действия с самими файлами - в `file_ops`.

mod acts;
mod choose;
mod dirs;
mod drag;
mod marks;
pub mod msg;
mod panel;
mod tree;
pub mod view;

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Instant,
};

use drag::{DragLabel, PressedRows};
use msg::FilesMsg;
use panel::{CollapsedPanel, ContentPlace, Panel};
use pepe_lib::infra::util::path_after_move;
use pepe_ui::draw::{
    self, DrawList, UiStyle,
    parts::{Painter, TreeMarks, TreeSpot},
};
use tree::{TreeState, tree_edit};
use view::{
    ExpandedFolders, FileTree, NameFieldRect, PANEL, PanelList, SPACE_ABOVE_SHARE, TREE,
    panel_list_area,
};

use crate::{
    disk::msg::DiskEvent,
    exec::{
        Component, ComponentId, Cx, Deadline, Event, RedrawNeed, TrackedMap, ViewId, ViewReader,
        ViewTypeId,
        input::{Action, Button, CursorIcon, HitInfo, HitSpot, Input, KeyAction},
        view::{
            Area, AreaId, AreaKey, EDITOR, Place, PlaceId, Point, Project, Rect, Stack, Window,
        },
        views_from_state,
    },
    file_ops::{
        msg::FileOpsEvent,
        view::{FileClipboard, NAME, NameField},
    },
    layout::{msg::LayoutMsg, view::FilesPanelWidth},
    panes::view::ShownFiles,
    vcs::view::names,
};

const TREE_ACTIONS: &[KeyAction] = &[
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListFirst,
    KeyAction::ListLast,
    KeyAction::ListAccept,
    KeyAction::ListExtendUp,
    KeyAction::ListExtendDown,
    KeyAction::ListOpenAside,
    KeyAction::TreeCollapse,
    KeyAction::TreeExpand,
    KeyAction::TreeNewFile,
    KeyAction::TreeNewFolder,
    KeyAction::TreeRename,
    KeyAction::TreeDelete,
    KeyAction::EditSelectAll,
    KeyAction::EditCut,
    KeyAction::EditCopy,
    KeyAction::EditPaste,
    KeyAction::EditUndo,
    KeyAction::EditRedo,
    KeyAction::PathCopy,
    KeyAction::PathCopyFromRoot,
    KeyAction::PathCopyName,
    KeyAction::FindProject,
    KeyAction::ReplaceProject,
    KeyAction::CommonCancel,
];

const EXPAND_DEADLINE: &str = "раскрытие директории при перетаскивании";
const SCROLL_DEADLINE: &str = "движение дерева";

/// Подпись под указателем при перетаскивании строк.
const DRAG_LABEL: AreaKey = AreaKey {
    component: ComponentId::Files,
    area: AreaId::DragPreview,
};

pub struct Files {
    tree: TrackedMap<TreeState>,
    panel: TrackedMap<Panel>,
    content_places: TrackedMap<ContentPlace>,
    collapsed_panel: TrackedMap<CollapsedPanel>,
    drag_label: TrackedMap<DragLabel>,
    pressed_rows: Option<PressedRows>,
    /// Каталоги, которые раскроются, как только появятся в дереве.
    folders_to_expand: HashSet<PathBuf>,
    /// Путь, к строке которого дерево прокрутится, как только она появится.
    scroll_target: Option<PathBuf>,
    /// Пути, которые выберутся, как только появятся; выбор пользователя их отменяет.
    pending_selection: Vec<PathBuf>,
    focused: bool,
}

views_from_state! { Files {
    tree: TreeState[id: ()] => {
        FileTree(id),
        ExpandedFolders(id),
        NameFieldRect(id),
        Area(AreaKey { component: ComponentId::Files, area: AreaId::Tree }),
    }
    panel: Panel[id: ()] => { Area(AreaKey { component: ComponentId::Files, area: AreaId::FilesPanel }) }
    content_places: ContentPlace[area: AreaKey] => { Place(PlaceId { area, parent: PANEL }) }
    collapsed_panel: CollapsedPanel[id: ()] => { Area(AreaKey { component: ComponentId::Files, area: AreaId::CollapsedPanel }) }
    drag_label: DragLabel[id: ()] => {
        Area(AreaKey { component: ComponentId::Files, area: AreaId::DragPreview }),
        Place(PlaceId { area: DRAG_LABEL, parent: DRAG_LABEL }),
    }
} }

impl Default for Files {
    fn default() -> Self {
        Files {
            tree: TrackedMap::with_initial([((), TreeState::new(PathBuf::new()))]),
            panel: TrackedMap::with_initial([((), Panel::default())]),
            content_places: TrackedMap::with_initial([(TREE, ContentPlace)]),
            collapsed_panel: TrackedMap::with_initial([((), CollapsedPanel)]),
            drag_label: TrackedMap::default(),
            pressed_rows: None,
            folders_to_expand: HashSet::new(),
            scroll_target: None,
            pending_selection: Vec::new(),
            focused: false,
        }
    }
}

/// Меню строки дерева; какие из действий показать, решает `row_menu`.
const ROW_MENU: [KeyAction; 10] = [
    KeyAction::ListOpenAside,
    KeyAction::TreeNewFile,
    KeyAction::TreeNewFolder,
    KeyAction::FindProject,
    KeyAction::ReplaceProject,
    KeyAction::TreeRename,
    KeyAction::EditCut,
    KeyAction::EditCopy,
    KeyAction::EditPaste,
    KeyAction::TreeDelete,
];
const PATH_ACTIONS: [KeyAction; 3] = [
    KeyAction::PathCopy,
    KeyAction::PathCopyFromRoot,
    KeyAction::PathCopyName,
];

fn has_project(tree_state: &TreeState) -> bool {
    !tree_state.tree.root().as_os_str().is_empty()
}

impl Files {
    /// Alt+1: раскрывает панель и ставит в неё фокус, а если он уже там - сворачивает её.
    fn toggle_panel(&mut self, cx: &mut Cx<Self>) {
        if !self.tree.get(&()).is_some_and(has_project) {
            return;
        }
        let is_collapsed = cx
            .read::<FilesPanelWidth>(&())
            .is_none_or(|width| *width == 0.0);
        let has_focus = self
            .tree
            .get(&())
            .is_some_and(|tree_state| tree_state.has_focus);
        match (is_collapsed, has_focus) {
            (true, _) => {
                cx.send(LayoutMsg::ExpandPanel);
                cx.focus(PANEL);
            }
            (false, true) => cx.send(LayoutMsg::TogglePanel),
            (false, false) => cx.focus(PANEL),
        }
    }

    /// Список компонента `component` появился или исчез.
    fn panel_list_changed(&mut self, component: ComponentId, cx: &mut Cx<Self>) {
        let is_shown = cx.read::<PanelList>(&component).is_some();
        let Some(panel) = self.panel.get(&()) else {
            return;
        };
        if panel.lists.contains(&component) == is_shown {
            return;
        }
        let area = panel_list_area(component);
        if is_shown {
            self.content_places.insert(area.clone(), ContentPlace, cx);
            if let Some(panel) = self.panel.get_mut(&(), cx) {
                panel.lists.push(component);
            }
            cx.send(LayoutMsg::ExpandPanel);
            return cx.focus(area);
        }
        self.content_places.remove(&area, cx);
        if let Some(panel) = self.panel.get_mut(&(), cx) {
            panel.lists.retain(|it| *it != component);
        }
        if cx
            .read::<Stack>(&())
            .is_some_and(|it| it.focused_root_child == PANEL)
        {
            cx.focus(EDITOR);
        }
    }

    /// Запоминает, в панели ли фокус. Строка ввода, которая взяла фокус у панели, вернёт его ей,
    /// поэтому он всё ещё считается у панели. Когда фокус ушёл, путь, показанный по просьбе, больше
    /// не выделяется.
    fn update_focus(&mut self, cx: &mut Cx<Self>) {
        let Some(stack) = cx.read::<Stack>(&()) else {
            return;
        };
        let has_focus = *stack.focus_without_input() == PANEL;
        if self
            .tree
            .get(&())
            .is_none_or(|tree_state| tree_state.has_focus == has_focus)
        {
            return;
        }
        if let Some(tree_state) = self.tree.get_mut(&(), cx) {
            tree_state.has_focus = has_focus;
            if !has_focus {
                tree_state.revealed_path = None;
            }
        }
    }

    /// Если открыт другой проект, начинает дерево заново.
    fn project_changed(&mut self, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&()).cloned().unwrap_or_default();
        if self.tree.get(&()).is_some_and(|it| it.tree.root() == root) {
            return;
        }
        self.end_drag(cx);
        (self.scroll_target, self.folders_to_expand) = (None, HashSet::new());
        self.pending_selection.clear();
        let tree_state = TreeState::new(root.clone());
        if has_project(&tree_state) {
            cx.send(LayoutMsg::ExpandPanel);
            self.read_dir(root, true, cx);
        }
        self.tree.insert((), tree_state, cx);
        self.update_focus(cx);
    }

    /// Путь `old` стал `new`: раскрытые каталоги и всё, что ждёт своих строк, переходит на новый
    /// путь.
    fn apply_move(&mut self, old: &Path, new: &Path, cx: &mut Cx<Self>) {
        let Some(tree_state) = self.tree.get_mut(&(), cx) else {
            return;
        };
        let open_folders = tree_state.tree.nodes().iter().filter(|node| node.open);
        let open_folders: Vec<PathBuf> = open_folders
            .filter_map(|it| path_after_move(&it.path, old, new))
            .collect();
        tree_state.tree.follow_move(old, new);
        let waiting_paths = tree_state.revealed_path.as_mut().into_iter();
        for path in waiting_paths
            .chain(&mut self.scroll_target)
            .chain(&mut self.pending_selection)
        {
            if let Some(new_path) = path_after_move(path, old, new) {
                *path = new_path;
            }
        }
        self.folders_to_expand = std::mem::take(&mut self.folders_to_expand)
            .into_iter()
            .map(|path| path_after_move(&path, old, new).unwrap_or(path))
            .chain(open_folders)
            .collect();
    }
}

impl Component for Files {
    const ID: ComponentId = ComponentId::Files;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Window,
        ViewTypeId::Project,
        ViewTypeId::Stack,
        ViewTypeId::PanelList,
        ViewTypeId::NameField,
    ];
    type Msg = FilesMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: FilesMsg, cx: &mut Cx<Self>) {
        match msg {
            FilesMsg::RaiseList(component) => {
                let is_covered = |panel: &Panel| {
                    panel.lists.contains(&component) && panel.lists.last() != Some(&component)
                };
                if self.panel.get(&()).is_some_and(is_covered)
                    && let Some(panel) = self.panel.get_mut(&(), cx)
                {
                    panel.lists.retain(|it| *it != component);
                    panel.lists.push(component);
                }
            }
            FilesMsg::FolderContents {
                dir,
                report_errors,
                answer,
            } => self.apply_folder_contents(dir, report_errors, answer, cx),
            FilesMsg::TogglePanelFocus => self.toggle_panel(cx),
            FilesMsg::Reveal(path) => self.reveal(path, cx),
            FilesMsg::RestoreExpanded(dirs) => {
                self.folders_to_expand.extend(dirs);
                self.expand_pending(cx);
            }
            FilesMsg::Done {
                changed_paths,
                paths_to_select,
            } => {
                self.reread(&changed_paths, false, cx);
                if !paths_to_select.is_empty() {
                    self.pending_selection = paths_to_select;
                }
                self.apply_pending_selection(cx);
            }
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::FileOps(FileOpsEvent::Moved { old, new }) => self.apply_move(old, new, cx),
            Event::Disk(DiskEvent::Changed { all: true, .. }) => self.reread_all(cx),
            Event::Disk(DiskEvent::Changed {
                created_or_deleted, ..
            }) => self.reread(created_or_deleted, true, cx),
            _ => {}
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Project(()) => self.project_changed(cx),
            ViewId::Stack(()) => {
                self.update_focus(cx);
                self.close_covered_lists(cx);
            }
            ViewId::PanelList(component) => self.panel_list_changed(*component, cx),
            ViewId::NameField(()) => self.show_name_error(cx),
            ViewId::Window(()) => {
                let focused = cx.read::<Window>(&()).is_some_and(|window| window.focused);
                if focused && !std::mem::replace(&mut self.focused, focused) {
                    self.reread_all(cx);
                }
                self.focused = focused;
            }
            _ => {}
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let has_list = self.panel.get(&()).is_some_and(|it| !it.lists.is_empty());
        match input {
            Input::Action(action, spot) => self.run_action(action, spot, cx),
            Input::Pointer {
                spot: HitSpot::FilesPanelHeader(spot),
                button: Button::Left,
                ..
            } => self.press_header_button(spot, cx),
            Input::Pointer {
                at,
                spot: HitSpot::Row(row),
                button,
                ..
            } => match button {
                Button::Left => self.press_row(row, cx),
                Button::Right => self.row_menu(row, at, cx),
                _ => {}
            },
            Input::Drag {
                at,
                autoscroll_seconds: seconds,
                ..
            } => self.drag_to(at, seconds, cx),
            Input::Release { at, is_dragged, .. } => self.finish_drag(at, is_dragged, cx),
            Input::Cancel(_) => _ = self.end_drag(cx),
            Input::Wheel { delta, phase, .. } if *area != AreaId::CollapsedPanel && !has_list => {
                self.wheel((delta, phase), cx);
            }
            Input::Wheel { delta, phase, .. } if *area == AreaId::FilesPanel => {
                self.list_wheel((delta, phase), cx);
            }
            _ => {}
        }
    }

    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        match area {
            AreaId::FilesPanel => Some(HitInfo {
                tooltip: self.name_error_tooltip(at, now, views),
                ..self.panel.get(&())?.hit_test(at, views)?
            }),
            AreaId::CollapsedPanel => CollapsedPanel::hit_test(at, views),
            AreaId::Tree => {
                // Перетаскивая строки, указатель могут увести за край дерева: оно прокручивается.
                let autoscrolls = self.pressed_rows.is_some()
                    && views.captured_source(&TREE).is_some()
                    && drag::autoscroll_speed(at, views) != 0.0;
                let Some(row) = self.row_under(at, now, views) else {
                    // Нажатие на пустое место достаётся панели: дерево фокуса не получает.
                    return autoscrolls.then(|| HitInfo {
                        autoscrolls,
                        ..HitInfo::default()
                    });
                };

                Some(HitInfo {
                    menu_action: Some(Action::Menu),
                    spot: HitSpot::Row(row),
                    cursor_icon: CursorIcon::Pointer,
                    click_group: (row, 0),
                    autoscrolls,
                    tooltip: self.submodule_tooltip(row, at, views),
                    ..HitInfo::default()
                })
            }
            _ => None,
        }
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        now: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        if let (AreaId::DragPreview, Some(label)) = (area, self.drag_label.get(&())) {
            return label.paint(rect, style, views, out);
        }
        let fonts = views.fonts();
        let painter = &mut Painter { out, style, fonts };
        match area {
            AreaId::FilesPanel => {
                if let Some(panel) = self.panel.get(&()) {
                    panel.paint(rect.area(), views, painter);
                }
            }
            AreaId::CollapsedPanel => CollapsedPanel::paint(rect, views, painter),
            AreaId::Tree => {
                let Some(tree_state) = self.tree.get(&()) else {
                    return;
                };
                let name_edit = tree_edit(&tree_state.tree, views.read::<NameField>(&()));
                let cut_files = views
                    .read::<FileClipboard>(&())
                    .filter(|clipboard| clipboard.is_cut);
                let marks = TreeMarks {
                    shown_path: (views.read::<ShownFiles>(&()))
                        .and_then(|panes| panes.active())
                        .map(PathBuf::as_path),
                    revealed_path: tree_state.revealed_path.as_deref(),
                    focused: tree_state.has_focus,
                    drop: (tree_state.drop_target.as_ref()).and_then(|dir| tree_state.row_of(dir)),
                    cut_paths: cut_files.map_or(&[], |clipboard| &clipboard.paths),
                    node_mark: &|path| marks::node_mark(path, views),
                };
                let hovered = match (views.hovered_spot(&TREE), views.hovered_spot(&NAME)) {
                    (Some(HitSpot::Row(row)), _) => Some(TreeSpot::Row(row)),
                    (_, Some(_)) => Some(TreeSpot::Field),
                    _ => None,
                };
                let (tree_area, top): (draw::PixelRect, f64) =
                    (rect.area(), tree_state.scroll.drawn_top(now));
                let name_colors = names(views);
                painter.part(tree_area, |painter| {
                    painter.tree(
                        tree_area,
                        (
                            &tree_state.tree,
                            top,
                            name_colors,
                            view::files_with_problems(views),
                        ),
                        name_edit,
                        marks,
                        hovered,
                    )
                });
            }
            _ => {}
        }
    }

    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        let tree_state = self.tree.get(&());
        let scroll_end = tree_state.and_then(|it| it.scroll.animation_end(now));
        let expands_at = (self.pressed_rows.as_ref()).and_then(PressedRows::expands_at);

        Deadline::nearest([
            scroll_end.map(|at| Deadline {
                at,
                redraw: RedrawNeed::UntilDeadline,
                name: SCROLL_DEADLINE,
            }),
            expands_at.map(|at| Deadline {
                at,
                redraw: RedrawNeed::Nothing,
                name: EXPAND_DEADLINE,
            }),
        ])
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        self.expand_hovered(cx);
    }

    /// Дерево, списки и ждущие раскрытия каталоги остаются. Перетаскивание и показ пути отменяются.
    /// Раскрытые каталоги читаются заново: чтение, которое шло, прервано.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Files {
            tree: std::mem::take(&mut self.tree),
            panel: std::mem::take(&mut self.panel),
            content_places: std::mem::take(&mut self.content_places),
            folders_to_expand: std::mem::take(&mut self.folders_to_expand),
            focused: self.focused,
            ..Files::default()
        };
        self.end_drag(cx);
        self.reread_all(cx);
    }
}
