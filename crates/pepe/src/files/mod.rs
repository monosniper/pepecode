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

use pepe_lib::infra::util::moved;
use pepe_ui::{
    draw::base::TreeMarks,
    draw::{
        self, Display, Look,
        pen::{Pen, TreeLit},
    },
};

use crate::{
    disk::msg::DiskEvent,
    exec::{
        Component, Cx, Due, Event, Family, Frames, KeyRef, Part, Seen, Tracked, feeds,
        input::{Act, Button, Cursor, Input, K, Source, Under},
        view::{
            Area, AreaId, AreaRef, EDITOR, Place, PlaceId, Point, Project, Rect, Stack, Window,
        },
    },
    file_ops::{
        msg::FileOpsEvent,
        view::{Clip, NAME, Naming},
    },
    layout::{msg::LayoutMsg, view::Split},
    panes::view::Shown,
    vcs::view::names,
};
use carry::{Carried, Held};
use msg::FilesMsg;
use panel::{Panel, Rail, Slot};
use shelf::{Shelf, edit};
use view::{Folders, Listing, NamePlace, PANEL, TREE, Tree, listing};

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
    part: Part::Files,
    area: AreaId::Ghost,
};

pub struct Files {
    shelf: Tracked<Shelf>,
    panel: Tracked<Panel>,
    slots: Tracked<Slot>,
    rail: Tracked<Rail>,
    carried: Tracked<Carried>,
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

feeds! { Files {
    shelf: Shelf[id: ()] => {
        Tree(id),
        Folders(id),
        NamePlace(id),
        Area(AreaRef { part: Part::Files, area: AreaId::Tree }),
    }
    panel: Panel[id: ()] => { Area(AreaRef { part: Part::Files, area: AreaId::Panel }) }
    slots: Slot[area: AreaRef] => { Place(PlaceId { area, by: PANEL }) }
    rail: Rail[id: ()] => { Area(AreaRef { part: Part::Files, area: AreaId::Rail }) }
    carried: Carried[id: ()] => {
        Area(AreaRef { part: Part::Files, area: AreaId::Ghost }),
        Place(PlaceId { area: CARRIED, by: CARRIED }),
    }
} }

impl Default for Files {
    fn default() -> Self {
        Files {
            shelf: Tracked::starting([((), Shelf::new(PathBuf::new()))]),
            panel: Tracked::starting([((), Panel::default())]),
            slots: Tracked::starting([(TREE, Slot)]),
            rail: Tracked::starting([((), Rail)]),
            carried: Tracked::default(),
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
        let hidden = cx.see::<Split>(&()).is_none_or(|split| split.panel == 0.0);
        let keys = self.shelf.get(&()).is_some_and(|shelf| shelf.keys);
        match (hidden, keys) {
            (true, _) => {
                cx.to(LayoutMsg::ShowPanel);
                cx.focus(PANEL);
            }
            (false, true) => cx.to(LayoutMsg::FlipPanel),
            (false, false) => cx.focus(PANEL),
        }
    }

    /// Список владельца `part` появился или исчез.
    fn offered(&mut self, part: Part, cx: &mut Cx<Self>) {
        let there = cx.see::<Listing>(&part).is_some();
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
            cx.to(LayoutMsg::ShowPanel);
            return cx.focus(area);
        }
        self.slots.remove(&area, cx);
        if let Some(panel) = self.panel.get_mut(&(), cx) {
            panel.lists.retain(|it| *it != part);
        }
        if cx.see::<Stack>(&()).is_some_and(|it| it.top == PANEL) {
            cx.focus(EDITOR);
        }
    }

    /// Клавиши, которые взяла строка ввода, - у панели, если к ней и вернутся; ушли совсем -
    /// показанное по просьбе гаснет.
    fn follow_keys(&mut self, cx: &mut Cx<Self>) {
        let Some(stack) = cx.see::<Stack>(&()) else {
            return;
        };
        let keys = *stack.ground() == PANEL;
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
        let root = cx.see::<Project>(&()).cloned().unwrap_or_default();
        if self.shelf.get(&()).is_some_and(|it| it.tree.root() == root) {
            return;
        }
        self.put_down(cx);
        (self.seek, self.unfold) = (None, HashSet::new());
        self.awaited.clear();
        let shelf = Shelf::new(root.clone());
        if opened(&shelf) {
            cx.to(LayoutMsg::ShowPanel);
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
    const PART: Part = Part::Files;
    const WATCHES: &'static [Family] = &[
        Family::Window,
        Family::Project,
        Family::Stack,
        Family::Listing,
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

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        match key {
            KeyRef::Project(()) => self.reopen(cx),
            KeyRef::Stack(()) => {
                self.follow_keys(cx);
                self.close_covered(cx);
            }
            KeyRef::Listing(part) => self.offered(*part, cx),
            KeyRef::Window(()) => {
                let focused = cx.see::<Window>(&()).is_some_and(|window| window.focused);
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
            Input::Act(act, _) => self.act(act, cx),
            Input::Pointer {
                source: Source::Head(spot),
                button: Button::Left,
                ..
            } => self.head(spot, cx),
            Input::Pointer {
                at,
                source: Source::Row(row),
                button,
                ..
            } => match button {
                Button::Left => self.press(row, cx),
                Button::Right => self.row_menu(row, at, cx),
                _ => {}
            },
            Input::Drag { at, pull, .. } => self.pull(at, pull, cx),
            Input::Drop { at, moved, .. } => self.dropped(at, moved, cx),
            Input::Cancel(_) => _ = self.put_down(cx),
            Input::Wheel { delta, phase, .. } if *area != AreaId::Rail && !listed => {
                self.wheel((delta, phase), cx);
            }
            Input::Wheel { delta, phase, .. } if *area == AreaId::Panel => {
                self.list_wheel((delta, phase), cx);
            }
            _ => {}
        }
    }

    fn under(&self, area: &AreaId, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
        match area {
            AreaId::Panel => self.panel.get(&())?.under(at, seen),
            AreaId::Rail => Rail::under(at, seen),
            AreaId::Tree => {
                // Несомое ведут и мимо дерева.
                let beyond = self.held.is_some()
                    && seen.grabbed(&TREE).is_some()
                    && carry::speed(at, seen) != 0.0;
                let Some(row) = self.row_under(at, now, seen) else {
                    // Пустое место - панели: клавиш дереву оно не отдаёт.
                    return beyond.then(|| Under {
                        beyond,
                        ..Under::default()
                    });
                };

                Some(Under {
                    menu: Some(Act::Menu),
                    source: Source::Row(row),
                    cursor: Cursor::Pointer,
                    spot: (row, 0),
                    beyond,
                    ..Under::default()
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
        seen: &Seen,
        out: &mut Display,
    ) {
        if let (AreaId::Ghost, Some(carried)) = (area, self.carried.get(&())) {
            return carried.paint(rect, look, seen, out);
        }
        let fonts = seen.fonts();
        let pen = &mut Pen { out, look, fonts };
        match area {
            AreaId::Panel => {
                if let Some(panel) = self.panel.get(&()) {
                    panel.paint(rect.area(), seen, pen);
                }
            }
            AreaId::Rail => Rail::paint(rect, seen, pen),
            AreaId::Tree => {
                let Some(shelf) = self.shelf.get(&()) else {
                    return;
                };
                let edit = edit(&shelf.tree, seen.see::<Naming>(&()));
                let cut = seen.see::<Clip>(&()).filter(|clip| clip.cut);
                let marks = TreeMarks {
                    shown: (seen.see::<Shown>(&()))
                        .and_then(|shown| shown.active())
                        .map(PathBuf::as_path),
                    found: shelf.found.as_deref(),
                    focused: shelf.keys,
                    drop: (shelf.drop.as_ref()).and_then(|dir| shelf.row_of(dir)),
                    cut: cut.map_or(&[], |clip| &clip.paths),
                };
                let lit = match (seen.hot(&TREE), seen.hot(&NAME)) {
                    (Some(Source::Row(row)), _) => Some(TreeLit::Row(row)),
                    (_, Some(_)) => Some(TreeLit::Field),
                    _ => None,
                };
                let (area, top): (draw::Area, f64) = (rect.area(), shelf.sight.drawn(now));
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

    fn next_deadline(&self, now: Instant, _: &Seen) -> Option<Due> {
        if let Some(at) = self.shelf.get(&()).and_then(|it| it.sight.due(now)) {
            let (frames, why) = (Frames::Until, GLIDE_DEADLINE);

            return Some(Due { at, frames, why });
        }
        let at = self.held.as_ref().and_then(Held::unfolds)?;
        let (frames, why) = (Frames::No, UNFOLD_DEADLINE);

        Some(Due { at, frames, why })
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
