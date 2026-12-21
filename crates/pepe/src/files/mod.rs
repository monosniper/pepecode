//! Панель файлов: дерево проекта и место списков в ней, чтение каталогов, выбор, меню. Действия с
//! файлами - `file_ops`.

mod acts;
mod carry;
mod choose;
mod dirs;
pub mod msg;
mod panel;
mod shelf;
pub mod view;

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Instant,
};

use carry::{Carried, Held};
use msg::FilesMsg;
use panel::{Panel, Rail, Slot};
use pepe_lib::infra::util::moved;
use pepe_ui::draw::{
    self, Display, Look,
    pen::{Pen, TreeLit, TreeMarks},
};
use shelf::{Shelf, edit};
use view::{ExpandedFolders, FileTree, NameFieldPlace, PANEL, PanelList, TREE, listing};

use crate::{
    disk::msg::DiskEvent,
    exec::{
        Component, ComponentId, Cx, Deadline, Event, RedrawNeed, TrackedMap, ViewId, ViewReader,
        ViewTypeId,
        input::{Action, Button, Cursor, HitInfo, Input, InputSource, K},
        view::{
            Area, AreaId, AreaRef, EDITOR, Place, PlaceId, Point, Project, Rect, Stack, Window,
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
const TREE_ACTS: &[K] = &[
    K::ListUp,
    K::ListDown,
    K::ListPageUp,
    K::ListPageDown,
    K::ListFirst,
    K::ListLast,
    K::ListAccept,
    K::ListExtendUp,
    K::ListExtendDown,
    K::ListOpenAside,
    K::TreeCollapse,
    K::TreeExpand,
    K::TreeNewFile,
    K::TreeNewFolder,
    K::TreeRename,
    K::TreeDelete,
    K::EditSelectAll,
    K::EditCut,
    K::EditCopy,
    K::EditPaste,
    K::EditUndo,
    K::EditRedo,
    K::PathCopy,
    K::PathCopyFromRoot,
    K::PathCopyName,
    K::CommonCancel,
];

/// Доля высоты дерева над строкой, которую в нём показывают, если её не было видно.
const LEAD: f64 = 1.0 / 3.0;

const UNFOLD_DEADLINE: &str = "раскрытие папки под протяжкой";
const GLIDE_DEADLINE: &str = "доезд дерева";

/// Плашка несомых строк.
const CARRIED: AreaRef = AreaRef {
    component: ComponentId::Files,
    area: AreaId::DragPreview,
};

pub struct Files {
    shelf: TrackedMap<Shelf>,
    panel: TrackedMap<Panel>,
    slots: TrackedMap<Slot>,
    rail: TrackedMap<Rail>,
    carried: TrackedMap<Carried>,
    held: Option<Held>,
    /// Каталоги, которые раскроются, как только появятся в дереве.
    unfold: HashSet<PathBuf>,
    /// Путь, к строке которого дерево прокрутится, как только она появится.
    seek: Option<PathBuf>,
    /// Пути, которые выберутся, как только появятся; выбор пользователя их отменяет.
    awaited: Vec<PathBuf>,
    /// Клавиши у окна.
    focused: bool,
}

views_from_state! { Files {
    shelf: Shelf[id: ()] => {
        FileTree(id),
        ExpandedFolders(id),
        NameFieldPlace(id),
        Area(AreaRef { component: ComponentId::Files, area: AreaId::Tree }),
    }
    panel: Panel[id: ()] => { Area(AreaRef { component: ComponentId::Files, area: AreaId::FilesPanel }) }
    slots: Slot[area: AreaRef] => { Place(PlaceId { area, parent: PANEL }) }
    rail: Rail[id: ()] => { Area(AreaRef { component: ComponentId::Files, area: AreaId::CollapsedPanel }) }
    carried: Carried[id: ()] => {
        Area(AreaRef { component: ComponentId::Files, area: AreaId::DragPreview }),
        Place(PlaceId { area: CARRIED, parent: CARRIED }),
    }
} }

impl Default for Files {
    fn default() -> Self {
        Files {
            shelf: TrackedMap::with_initial([((), Shelf::new(PathBuf::new()))]),
            panel: TrackedMap::with_initial([((), Panel::default())]),
            slots: TrackedMap::with_initial([(TREE, Slot)]),
            rail: TrackedMap::with_initial([((), Rail)]),
            carried: TrackedMap::default(),
            held: None,
            unfold: HashSet::new(),
            seek: None,
            awaited: Vec::new(),
            focused: false,
        }
    }
}

/// Действия меню строки: для файла ли они и только ли когда есть что вставить.
const ROW_MENU: [K; 8] = [
    K::ListOpenAside,
    K::TreeNewFile,
    K::TreeNewFolder,
    K::TreeRename,
    K::EditCut,
    K::EditCopy,
    K::EditPaste,
    K::TreeDelete,
];
const PATHS: [K; 3] = [K::PathCopy, K::PathCopyFromRoot, K::PathCopyName];

/// Открыт ли проект.
fn opened(shelf: &Shelf) -> bool {
    !shelf.tree.root().as_os_str().is_empty()
}

/// Панель и чужие перемены.
impl Files {
    /// Alt+1.
    fn flip(&mut self, cx: &mut Cx<Self>) {
        if !self.shelf.get(&()).is_some_and(opened) {
            return;
        }
        let hidden = cx.read::<Split>(&()).is_none_or(|split| split.panel == 0.0);
        let keys = self.shelf.get(&()).is_some_and(|shelf| shelf.keys);
        match (hidden, keys) {
            (true, _) => {
                cx.send(LayoutMsg::ShowPanel);
                cx.focus(PANEL);
            }
            (false, true) => cx.send(LayoutMsg::FlipPanel),
            (false, false) => cx.focus(PANEL),
        }
    }

    /// Список владельца `part` появился или исчез.
    fn offered(&mut self, part: ComponentId, cx: &mut Cx<Self>) {
        let there = cx.read::<PanelList>(&part).is_some();
        let Some(panel) = self.panel.get(&()) else {
            return;
        };
        if panel.lists.contains(&part) == there {
            return;
        }
        let area = listing(part);
        if there {
            self.slots.insert(area.clone(), Slot, cx);
            if let Some(panel) = self.panel.get_mut(&(), cx) {
                panel.lists.push(part);
            }
            cx.send(LayoutMsg::ShowPanel);
            return cx.focus(area);
        }
        self.slots.remove(&area, cx);
        if let Some(panel) = self.panel.get_mut(&(), cx) {
            panel.lists.retain(|it| *it != part);
        }
        if cx
            .read::<Stack>(&())
            .is_some_and(|it| it.focused_root_child == PANEL)
        {
            cx.focus(EDITOR);
        }
    }

    /// Клавиши, которые взяла строка ввода, - у панели, если к ней и вернутся; ушли совсем -
    /// показанное по просьбе гаснет.
    fn follow_keys(&mut self, cx: &mut Cx<Self>) {
        let Some(stack) = cx.read::<Stack>(&()) else {
            return;
        };
        let keys = *stack.focus_without_input() == PANEL;
        if self.shelf.get(&()).is_none_or(|shelf| shelf.keys == keys) {
            return;
        }
        if let Some(shelf) = self.shelf.get_mut(&(), cx) {
            shelf.keys = keys;
            if !keys {
                shelf.found = None;
            }
        }
    }

    /// Открыт другой проект.
    fn reopen(&mut self, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&()).cloned().unwrap_or_default();
        if self.shelf.get(&()).is_some_and(|it| it.tree.root() == root) {
            return;
        }
        self.put_down(cx);
        (self.seek, self.unfold) = (None, HashSet::new());
        self.awaited.clear();
        let shelf = Shelf::new(root.clone());
        if opened(&shelf) {
            cx.send(LayoutMsg::ShowPanel);
            self.list(root, true, cx);
        }
        self.shelf.insert((), shelf, cx);
        self.follow_keys(cx);
    }

    /// Путь `old` переехал в `new`: раскрытые каталоги и ждущее - за ним.
    fn moved(&mut self, old: &Path, new: &Path, cx: &mut Cx<Self>) {
        let Some(shelf) = self.shelf.get_mut(&(), cx) else {
            return;
        };
        let open = shelf.tree.nodes().iter().filter(|node| node.open);
        let open: Vec<PathBuf> = open.filter_map(|it| moved(&it.path, old, new)).collect();
        shelf.tree.moved(old, new);
        let found = shelf.found.as_mut().into_iter();
        for path in found.chain(&mut self.seek).chain(&mut self.awaited) {
            if let Some(now) = moved(path, old, new) {
                *path = now;
            }
        }
        self.unfold = std::mem::take(&mut self.unfold)
            .into_iter()
            .map(|path| moved(&path, old, new).unwrap_or(path))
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
            FilesMsg::Listed { dir, loud, answer } => self.listed(dir, loud, answer, cx),
            FilesMsg::Panel => self.flip(cx),
            FilesMsg::Show(path) => self.show(path, cx),
            FilesMsg::Resume(dirs) => {
                self.unfold.extend(dirs);
                self.unfold(cx);
            }
            FilesMsg::Done { changed, chosen } => {
                self.reread(&changed, false, cx);
                if !chosen.is_empty() {
                    self.awaited = chosen;
                }
                self.settle(cx);
            }
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::FileOps(FileOpsEvent::Moved { old, new }) => self.moved(old, new, cx),
            Event::Disk(DiskEvent::Changed { all: true, .. }) => self.list_all(cx),
            Event::Disk(DiskEvent::Changed { moved, .. }) => self.reread(moved, true, cx),
            _ => {}
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::Project(()) => self.reopen(cx),
            ViewId::Stack(()) => {
                self.follow_keys(cx);
                self.close_covered(cx);
            }
            ViewId::PanelList(part) => self.offered(*part, cx),
            ViewId::Window(()) => {
                let focused = cx.read::<Window>(&()).is_some_and(|window| window.focused);
                if focused && !std::mem::replace(&mut self.focused, focused) {
                    self.list_all(cx);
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
                source: InputSource::FilesPanelHeader(spot),
                button: Button::Left,
                ..
            } => self.head(spot, cx),
            Input::Pointer {
                at,
                source: InputSource::Row(row),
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
            } => self.pull(at, pull, cx),
            Input::Release { at, moved, .. } => self.dropped(at, moved, cx),
            Input::Cancel(_) => _ = self.put_down(cx),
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
        seen: &ViewReader,
    ) -> Option<HitInfo> {
        match area {
            AreaId::FilesPanel => self.panel.get(&())?.under(at, seen),
            AreaId::CollapsedPanel => Rail::under(at, seen),
            AreaId::Tree => {
                // Несомое ведут и мимо дерева.
                let beyond = self.held.is_some()
                    && seen.captured_source(&TREE).is_some()
                    && carry::speed(at, seen) != 0.0;
                let Some(row) = self.row_under(at, now, seen) else {
                    // Пустое место - панели: клавиш дереву оно не отдаёт.
                    return beyond.then(|| HitInfo {
                        autoscrolls: beyond,
                        ..HitInfo::default()
                    });
                };

                Some(HitInfo {
                    menu_action: Some(Action::Menu),
                    source: InputSource::Row(row),
                    cursor: Cursor::Pointer,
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
        look: &Look,
        seen: &ViewReader,
        out: &mut Display,
    ) {
        if let (AreaId::DragPreview, Some(carried)) = (area, self.carried.get(&())) {
            return carried.paint(rect, look, seen, out);
        }
        let fonts = seen.fonts();
        let pen = &mut Pen { out, look, fonts };
        match area {
            AreaId::FilesPanel => {
                if let Some(panel) = self.panel.get(&()) {
                    panel.paint(rect.area(), seen, pen);
                }
            }
            AreaId::CollapsedPanel => Rail::paint(rect, seen, pen),
            AreaId::Tree => {
                let Some(shelf) = self.shelf.get(&()) else {
                    return;
                };
                let edit = edit(&shelf.tree, seen.read::<NameField>(&()));
                let cut = seen.read::<FileClipboard>(&()).filter(|clip| clip.cut);
                let marks = TreeMarks {
                    shown: (seen.read::<ShownFiles>(&()))
                        .and_then(|shown| shown.active())
                        .map(PathBuf::as_path),
                    found: shelf.found.as_deref(),
                    focused: shelf.keys,
                    drop: (shelf.drop.as_ref()).and_then(|dir| shelf.row_of(dir)),
                    cut: cut.map_or(&[], |clip| &clip.paths),
                };
                let lit = match (seen.hovered_source(&TREE), seen.hovered_source(&NAME)) {
                    (Some(InputSource::Row(row)), _) => Some(TreeLit::Row(row)),
                    (_, Some(_)) => Some(TreeLit::Field),
                    _ => None,
                };
                let (area, top): (draw::Area, f64) = (rect.area(), shelf.sight.drawn_top(now));
                let names = names(seen);
                pen.part(area, |pen| {
                    pen.tree(
                        area,
                        (&shelf.tree, top, names, view::flagged(seen)),
                        edit,
                        marks,
                        lit,
                    )
                });
            }
            _ => {}
        }
    }

    fn next_deadline(&self, now: Instant, _: &ViewReader) -> Option<Deadline> {
        if let Some(at) = self
            .shelf
            .get(&())
            .and_then(|it| it.sight.animation_end(now))
        {
            let (frames, why) = (RedrawNeed::UntilDeadline, GLIDE_DEADLINE);

            return Some(Deadline {
                at,
                redraw: frames,
                name: why,
            });
        }
        let at = self.held.as_ref().and_then(Held::unfolds)?;
        let (frames, why) = (RedrawNeed::Nothing, UNFOLD_DEADLINE);

        Some(Deadline {
            at,
            redraw: frames,
            name: why,
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        self.unfold_under(cx);
    }

    /// Дерево, списки и то, что раскроется, остаются; несомое, чтения и показ пути отменены:
    /// каталог, чьё чтение пропало, раскрыт без строк до следующей перемены в нём.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Files {
            shelf: std::mem::take(&mut self.shelf),
            panel: std::mem::take(&mut self.panel),
            slots: std::mem::take(&mut self.slots),
            unfold: std::mem::take(&mut self.unfold),
            focused: self.focused,
            ..Files::default()
        };
        self.put_down(cx);
    }
}
