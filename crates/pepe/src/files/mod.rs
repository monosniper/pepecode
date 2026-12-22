//! Панель файлов: дерево проекта и место списков в ней, чтение каталогов, выбор, меню. Действия с
//! файлами - `file_ops`.

mod acts;
mod choose;
mod dirs;
mod drag;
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
use view::{ExpandedFolders, FileTree, NameFieldRect, PANEL, PanelList, TREE, panel_list_area};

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
    layout::{msg::LayoutMsg, view::Split},
    panes::view::ShownFiles,
    vcs::view::names,
};

/// Действия дерева.
const TREE_ACTS: &[KeyAction] = &[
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
    KeyAction::CommonCancel,
];

/// Доля высоты дерева над строкой, которую в нём показывают, если её не было видно.
const SPACE_ABOVE_SHARE: f64 = 1.0 / 3.0;

const EXPAND_DEADLINE: &str = "раскрытие папки при перетаскивании";
const SCROLL_DEADLINE: &str = "движение дерева";

/// Подпись перетаскиваемых строк.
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
    /// Фокус у окна.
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

/// Действия меню строки: для файла ли они и только ли когда есть что вставить.
const ROW_MENU: [KeyAction; 8] = [
    KeyAction::ListOpenAside,
    KeyAction::TreeNewFile,
    KeyAction::TreeNewFolder,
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

/// Открыт ли проект.
fn has_project(shelf: &TreeState) -> bool {
    !shelf.tree.root().as_os_str().is_empty()
}

/// Панель и изменения снаружи.
impl Files {
    /// Alt+1.
    fn toggle_panel(&mut self, cx: &mut Cx<Self>) {
        if !self.tree.get(&()).is_some_and(has_project) {
            return;
        }
        let hidden = cx.read::<Split>(&()).is_none_or(|split| split.panel == 0.0);
        let keys = self.tree.get(&()).is_some_and(|shelf| shelf.has_focus);
        match (hidden, keys) {
            (true, _) => {
                cx.send(LayoutMsg::ExpandPanel);
                cx.focus(PANEL);
            }
            (false, true) => cx.send(LayoutMsg::TogglePanel),
            (false, false) => cx.focus(PANEL),
        }
    }

    /// Список владельца `component` появился или исчез.
    fn panel_list_changed(&mut self, component: ComponentId, cx: &mut Cx<Self>) {
        let there = cx.read::<PanelList>(&component).is_some();
        let Some(panel) = self.panel.get(&()) else {
            return;
        };
        if panel.lists.contains(&component) == there {
            return;
        }
        let area = panel_list_area(component);
        if there {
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

    /// Фокус, который взяла строка ввода, - у панели, если к ней и вернётся; ушёл совсем -
    /// показанное по просьбе исчезает.
    fn update_focus(&mut self, cx: &mut Cx<Self>) {
        let Some(stack) = cx.read::<Stack>(&()) else {
            return;
        };
        let keys = *stack.focus_without_input() == PANEL;
        if self
            .tree
            .get(&())
            .is_none_or(|shelf| shelf.has_focus == keys)
        {
            return;
        }
        if let Some(shelf) = self.tree.get_mut(&(), cx) {
            shelf.has_focus = keys;
            if !keys {
                shelf.revealed_path = None;
            }
        }
    }

    /// Открыт другой проект.
    fn reopen(&mut self, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&()).cloned().unwrap_or_default();
        if self.tree.get(&()).is_some_and(|it| it.tree.root() == root) {
            return;
        }
        self.end_drag(cx);
        (self.scroll_target, self.folders_to_expand) = (None, HashSet::new());
        self.pending_selection.clear();
        let shelf = TreeState::new(root.clone());
        if has_project(&shelf) {
            cx.send(LayoutMsg::ExpandPanel);
            self.read_dir(root, true, cx);
        }
        self.tree.insert((), shelf, cx);
        self.update_focus(cx);
    }

    /// Путь `old` переехал в `new`: раскрытые каталоги и ждущее - за ним.
    fn apply_move(&mut self, old: &Path, new: &Path, cx: &mut Cx<Self>) {
        let Some(shelf) = self.tree.get_mut(&(), cx) else {
            return;
        };
        let open = shelf.tree.nodes().iter().filter(|node| node.open);
        let open: Vec<PathBuf> = open
            .filter_map(|it| path_after_move(&it.path, old, new))
            .collect();
        shelf.tree.follow_move(old, new);
        let found = shelf.revealed_path.as_mut().into_iter();
        for path in found
            .chain(&mut self.scroll_target)
            .chain(&mut self.pending_selection)
        {
            if let Some(now) = path_after_move(path, old, new) {
                *path = now;
            }
        }
        self.folders_to_expand = std::mem::take(&mut self.folders_to_expand)
            .into_iter()
            .map(|path| path_after_move(&path, old, new).unwrap_or(path))
            .chain(open)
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
    ];
    type Msg = FilesMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: FilesMsg, cx: &mut Cx<Self>) {
        match msg {
            FilesMsg::FolderContents {
                dir,
                report_errors: loud,
                answer,
            } => self.apply_folder_contents(dir, loud, answer, cx),
            FilesMsg::TogglePanelFocus => self.toggle_panel(cx),
            FilesMsg::Reveal(path) => self.reveal(path, cx),
            FilesMsg::RestoreExpanded(dirs) => {
                self.folders_to_expand.extend(dirs);
                self.expand_pending(cx);
            }
            FilesMsg::Done {
                changed,
                paths_to_select: chosen,
            } => {
                self.reread(&changed, false, cx);
                if !chosen.is_empty() {
                    self.pending_selection = chosen;
                }
                self.apply_pending_selection(cx);
            }
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::FileOps(FileOpsEvent::Moved { old, new }) => self.apply_move(old, new, cx),
            Event::Disk(DiskEvent::Changed { all: true, .. }) => self.reread_all(cx),
            Event::Disk(DiskEvent::Changed { moved, .. }) => self.reread(moved, true, cx),
            _ => {}
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::Project(()) => self.reopen(cx),
            ViewId::Stack(()) => {
                self.update_focus(cx);
                self.close_covered(cx);
            }
            ViewId::PanelList(part) => self.panel_list_changed(*part, cx),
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
        let listed = self.panel.get(&()).is_some_and(|it| !it.lists.is_empty());
        match input {
            Input::Action(act, _) => self.act(act, cx),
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
                Button::Left => self.press(row, cx),
                Button::Right => self.row_menu(row, at, cx),
                _ => {}
            },
            Input::Drag {
                at,
                autoscroll_seconds: pull,
                ..
            } => self.drag_to(at, pull, cx),
            Input::Release { at, moved, .. } => self.finish_drag(at, moved, cx),
            Input::Cancel(_) => _ = self.end_drag(cx),
            Input::Wheel { delta, phase, .. } if *area != AreaId::CollapsedPanel && !listed => {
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
            AreaId::FilesPanel => self.panel.get(&())?.under(at, views),
            AreaId::CollapsedPanel => CollapsedPanel::under(at, views),
            AreaId::Tree => {
                // Перетаскиваемое тянут и мимо дерева.
                let beyond = self.pressed_rows.is_some()
                    && views.captured_source(&TREE).is_some()
                    && drag::autoscroll_speed(at, views) != 0.0;
                let Some(row) = self.row_under(at, now, views) else {
                    // Пустое место - панели: фокус дереву оно не отдаёт.
                    return beyond.then(|| HitInfo {
                        autoscrolls: beyond,
                        ..HitInfo::default()
                    });
                };

                Some(HitInfo {
                    menu_action: Some(Action::Menu),
                    spot: HitSpot::Row(row),
                    cursor_icon: CursorIcon::Pointer,
                    click_group: (row, 0),
                    autoscrolls: beyond,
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
        if let (AreaId::DragPreview, Some(carried)) = (area, self.drag_label.get(&())) {
            return carried.paint(rect, style, views, out);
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
                let Some(shelf) = self.tree.get(&()) else {
                    return;
                };
                let edit = tree_edit(&shelf.tree, views.read::<NameField>(&()));
                let cut = views.read::<FileClipboard>(&()).filter(|clip| clip.cut);
                let marks = TreeMarks {
                    shown: (views.read::<ShownFiles>(&()))
                        .and_then(|shown| shown.active())
                        .map(PathBuf::as_path),
                    found: shelf.revealed_path.as_deref(),
                    focused: shelf.has_focus,
                    drop: (shelf.drop_target.as_ref()).and_then(|dir| shelf.row_of(dir)),
                    cut: cut.map_or(&[], |clip| &clip.paths),
                };
                let hovered = match (views.hovered_spot(&TREE), views.hovered_spot(&NAME)) {
                    (Some(HitSpot::Row(row)), _) => Some(TreeSpot::Row(row)),
                    (_, Some(_)) => Some(TreeSpot::Field),
                    _ => None,
                };
                let (within, top): (draw::PixelRect, f64) =
                    (rect.area(), shelf.scroll.drawn_top(now));
                let names = names(views);
                painter.part(within, |painter| {
                    painter.tree(
                        within,
                        (&shelf.tree, top, names, view::files_with_problems(views)),
                        edit,
                        marks,
                        hovered,
                    )
                });
            }
            _ => {}
        }
    }

    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        if let Some(at) = self
            .tree
            .get(&())
            .and_then(|it| it.scroll.animation_end(now))
        {
            let (frames, why) = (RedrawNeed::UntilDeadline, SCROLL_DEADLINE);

            return Some(Deadline {
                at,
                redraw: frames,
                name: why,
            });
        }
        let at = self
            .pressed_rows
            .as_ref()
            .and_then(PressedRows::expands_at)?;
        let (frames, why) = (RedrawNeed::Nothing, EXPAND_DEADLINE);

        Some(Deadline {
            at,
            redraw: frames,
            name: why,
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        self.expand_hovered(cx);
    }

    /// Дерево, списки и то, что раскроется, остаются; перетаскиваемое, чтения и показ пути
    /// отменены: каталог, чьё чтение пропало, раскрыт без строк до следующей перемены в нём.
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
    }
}
