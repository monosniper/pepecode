//! Панель файлов: дерево проекта и место списков в ней, чтение каталогов, выбор, меню. Действия с
//! файлами - `file_ops`.

mod carry;
pub mod msg;
mod panel;
mod shelf;
pub mod view;

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::Entry;
use pepe_lib::{
    editor::tabs::PathForm,
    infra::{guard::NOTICE, util::moved},
    keymap::Gesture,
};
use pepe_ui::{
    draw::base::{HeadSpot, TreeMarks},
    draw::{
        self, Display, Look,
        pen::{Pen, TreeLit},
    },
    text::Phrase,
};
use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    disk::msg::DiskEvent,
    exec::{
        Component, Cx, Due, Event, Family, Frames, KeyRef, Part, Seen, Tracked, feeds,
        input::{Act, Button, Cursor, Grab, Input, K, Source, Under},
        view::{
            Area, AreaId, AreaRef, EDITOR, Held as Mods, Origin, Place, PlaceId, Point, Project,
            Rect, Sign, Stack, Window,
        },
        work::{Answer, Lane, Query, Slot as At},
    },
    file_ops::{
        msg::{FileOpsEvent, FileOpsMsg},
        view::{Clip, NAME, Naming},
    },
    layout::{msg::LayoutMsg, view::Split},
    panes::view::Shown,
    popup::msg::{Anchor, PopupMsg},
    status::msg::StatusMsg,
    talk::msg::TalkMsg,
    texts::msg::{How, TextsMsg},
    vcs::{msg::VcsMsg, view::names},
    widget::list::step,
};
use carry::{Carried, Held};
use msg::FilesMsg;
use panel::{Panel, Rail, Slot};
use shelf::{Shelf, edit, page};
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

/// Чтение каталогов.
impl Files {
    /// Читает каталог `dir`; прежнее его чтение больше не ждут. `loud` - просьба пользователя:
    /// знак работы и отказ словами, иначе нечитаемый каталог пуст.
    fn list(&mut self, dir: PathBuf, loud: bool, cx: &mut Cx<Self>) {
        let of = dir.clone();
        let query = Query::new(Lane::Reads, move |world| {
            let read = world.list(&of);

            read.map_err(|error| format!("{}: {error}", of.display()))
        });
        let query = query.at(At::of("dir", &dir));
        let query = if loud {
            query.sign(Sign::Listing)
        } else {
            query
        };
        cx.query(query, move |answer| FilesMsg::Listed {
            dir: dir.clone(),
            loud,
            answer,
        });
    }

    /// Корень и раскрытые каталоги - заново.
    fn list_all(&mut self, cx: &mut Cx<Self>) {
        let Some(shelf) = self.shelf.get(&()).filter(|it| opened(it)) else {
            return;
        };
        let open = shelf.tree.nodes().iter().filter(|node| node.open);
        let root = shelf.tree.root().to_owned();
        let dirs: Vec<PathBuf> = [root]
            .into_iter()
            .chain(open.map(|node| node.path.clone()))
            .collect();
        for dir in dirs {
            self.list(dir, false, cx);
        }
    }

    /// Заново - показанные каталоги, ближайшие к путям `paths`; с `direct` - только те, в которых
    /// пути лежат.
    fn reread(&mut self, paths: &[PathBuf], direct: bool, cx: &mut Cx<Self>) {
        let Some(shelf) = self.shelf.get(&()).filter(|it| opened(it)) else {
            return;
        };
        let root = shelf.tree.root();
        let open = shelf.tree.nodes().iter().filter(|node| node.open);
        let shown: HashSet<&Path> = open.map(|node| node.path.as_path()).chain([root]).collect();
        let above = if direct { 1 } else { usize::MAX };
        let mut dirs: Vec<PathBuf> = Vec::new();
        for path in paths {
            let mut near = path.ancestors().skip(1).take(above);
            if let Some(dir) = near.find(|dir| shown.contains(dir))
                && !dirs.iter().any(|it| it == dir)
            {
                dirs.push(dir.to_owned());
            }
        }
        for dir in dirs {
            self.list(dir, false, cx);
        }
    }

    fn listed(
        &mut self,
        dir: PathBuf,
        loud: bool,
        answer: Answer<Result<Vec<Entry>, String>>,
        cx: &mut Cx<Self>,
    ) {
        let read = match answer {
            Answer::Fresh(read) | Answer::Cached(read) => read,
            Answer::Failed => Err(NOTICE.into()),
        };
        let entries = match read {
            Ok(entries) => entries,
            Err(error) if loud => return cx.to(StatusMsg::Fail(error)),
            Err(_) => Vec::new(),
        };
        let page = self.page(&cx.seen());
        let Some(shelf) = self.shelf.get_mut(&(), cx) else {
            return;
        };
        // Каталог, свёрнутый, пока читался, не трогается.
        let Some(unread) = shelf.tree.list(&dir, entries) else {
            return;
        };
        let rows = shelf.rows(page);
        shelf.sight.roll(0.0, rows, cx.now);
        for dir in unread {
            self.list(dir, false, cx);
        }
        self.unfold(cx);
        self.settle(cx);
    }

    /// Каталоги, ждущие раскрытия, которые уже есть в дереве, раскрываются и читаются.
    fn unfold(&mut self, cx: &mut Cx<Self>) {
        let Some(shelf) = self.shelf.get(&()) else {
            return;
        };
        let unfold = &mut self.unfold;
        let nodes = shelf.tree.nodes().iter().enumerate();
        let waited = nodes.filter(|(_, it)| it.dir && !it.open && unfold.remove(&it.path));
        // Раскрытие строк не добавляет: номера остаются.
        for row in waited.map(|(row, _)| row).collect::<Vec<_>>() {
            let dir = (self.shelf.get_mut(&(), cx))
                .and_then(|shelf| shelf.tree.toggle(row).map(Path::to_owned));
            if let Some(dir) = dir {
                self.list(dir, false, cx);
            }
        }
    }

    /// Ждавшие своих строк выбраны, к показываемой дерево прокручено.
    fn settle(&mut self, cx: &mut Cx<Self>) {
        let Some(shelf) = self.shelf.get(&()) else {
            return;
        };
        let there = |path: &PathBuf| shelf.row_of(path).is_some();
        if self.awaited.last().is_some_and(there) {
            let chosen = std::mem::take(&mut self.awaited);
            if let Some(shelf) = self.shelf.get_mut(&(), cx) {
                shelf.tree.choose_all(chosen);
            }
        }
        let page = self.page(&cx.seen());
        let sought = |shelf: &Shelf| shelf.chosen().map(|node| &node.path) == self.seek.as_ref();
        if self.seek.is_some()
            && self.shelf.get(&()).is_some_and(sought)
            && let Some(shelf) = self.shelf.get_mut(&(), cx)
            && let Some(row) = shelf.tree.selected()
        {
            self.seek = None;
            let rows = shelf.rows(page);
            shelf.sight.show_below(row, LEAD, rows, cx.now);
        }
    }
}

/// Открыт ли проект.
fn opened(shelf: &Shelf) -> bool {
    !shelf.tree.root().as_os_str().is_empty()
}

/// Выбор и раскрытие.
impl Files {
    /// Сколько строк дерева видно.
    fn page(&self, seen: &Seen) -> f64 {
        let place = seen.place(&TREE);

        place.map_or(0.0, |(_, place)| page(place.rect.height, seen.look()))
    }

    /// Строка дерева в точке `at` окна.
    fn row_at(&self, at: Point, cx: &Cx<Self>) -> Option<usize> {
        self.row_under(at, cx.now, &cx.seen())
    }

    fn row_under(&self, at: Point, now: Instant, seen: &Seen) -> Option<usize> {
        let place = seen.place(&TREE)?.1.rect;
        let naming = seen.see::<Naming>(&());
        let inside = Point {
            x: at.x - place.x,
            y: at.y - place.y,
        };
        let shelf = self.shelf.get(&())?;

        shelf.under(inside, place.area(), naming, (seen.look(), now))
    }

    /// Выбор меняет пользователь: ждавшее своих строк больше не выберется.
    fn choosing(&mut self, cx: &mut Cx<Self>) -> Option<&mut Shelf> {
        self.awaited.clear();

        self.shelf.get_mut(&(), cx)
    }

    fn select(&mut self, row: usize, cx: &mut Cx<Self>) {
        if let Some(shelf) = self.choosing(cx) {
            shelf.tree.select(row);
        }
    }

    /// Выбранная строка видна; доезд колеса прерван.
    fn show_chosen(&mut self, page: f64, cx: &mut Cx<Self>) {
        let now = cx.now;
        if let Some(shelf) = self.shelf.get_mut(&(), cx) {
            let rows = shelf.rows(page);
            match shelf.tree.selected() {
                Some(row) => shelf.sight.show(row, rows, now),
                None => shelf.sight.roll(0.0, rows, now),
            }
        }
    }

    /// Каталог строки `row` раскрывается и читается или сворачивается.
    fn toggle(&mut self, row: usize, cx: &mut Cx<Self>) {
        let (page, now) = (self.page(&cx.seen()), cx.now);
        let Some(shelf) = self.shelf.get_mut(&(), cx) else {
            return;
        };
        let dir = shelf.tree.toggle(row).map(Path::to_owned);
        let rows = shelf.rows(page);
        shelf.sight.roll(0.0, rows, now);
        if let Some(dir) = dir {
            self.list(dir, true, cx);
        }
    }

    /// Каталог строки `row` раскрывается или сворачивается, файл открывается.
    fn enter(&mut self, row: usize, cx: &mut Cx<Self>) {
        let node = self.shelf.get(&()).and_then(|it| it.tree.nodes().get(row));
        match node {
            Some(node) if node.dir => self.toggle(row, cx),
            Some(node) => open(node.path.clone(), false, cx),
            None => {}
        }
    }

    /// Выбранный файл - в соседнюю панель редактора.
    fn open_aside(&self, cx: &mut Cx<Self>) {
        let chosen = self.shelf.get(&()).and_then(Shelf::chosen);
        if let Some(node) = chosen.filter(|node| !node.dir) {
            open(node.path.clone(), true, cx);
        }
    }

    /// Клавиша дерева: ход по строкам, выделение с Shift, раскрытие, открытие; выбранная строка
    /// видна.
    fn walk(&mut self, act: K, cx: &mut Cx<Self>) {
        let page = self.page(&cx.seen());
        let Some(shelf) = self.shelf.get(&()) else {
            return;
        };
        let (row, rows) = (shelf.tree.selected(), shelf.rows(page.max(1.0)));
        // Без выбранной строки любая клавиша списка выбирает первую.
        let to = step(act, row.unwrap_or(0), rows, true, |_| false);
        let to = to.map(|to| if row.is_some() { to } else { 0 });
        let folder = shelf.chosen().filter(|node| node.dir).map(|node| node.open);
        let extends = matches!(act, K::ListExtendUp | K::ListExtendDown);
        match (act, row) {
            _ if let Some(to) = to => {
                if let Some(shelf) = self.choosing(cx) {
                    match extends {
                        true => shelf.tree.extend(to),
                        false => shelf.tree.select(to),
                    }
                }
            }
            (K::ListOpenAside, Some(_)) => return self.open_aside(cx),
            (K::ListAccept, Some(row)) => self.enter(row, cx),
            // Вправо: свёрнутый каталог раскрывается, с раскрытого выбор идёт внутрь.
            (K::TreeExpand, Some(row)) if folder == Some(false) => self.enter(row, cx),
            (K::TreeExpand, Some(row)) if shelf.tree.parent(row + 1) == Some(row) => {
                self.select(row + 1, cx);
            }
            // Влево: раскрытый каталог сворачивается, с остальных строк выбор идёт на их каталог.
            (K::TreeCollapse, Some(row)) if folder == Some(true) => self.enter(row, cx),
            (K::TreeCollapse, Some(row)) => {
                if let Some(parent) = shelf.tree.parent(row) {
                    self.select(parent, cx);
                }
            }
            _ => return,
        }
        self.show_chosen(page, cx);
    }

    /// Нажата строка `row`: Ctrl - отметка, Shift - выделение до неё, иначе её и выделенное с ней
    /// можно понести.
    fn press(&mut self, row: usize, cx: &mut Cx<Self>) {
        let mods = cx.see::<Mods>(&()).copied().unwrap_or_default();
        let Some(shelf) = self.choosing(cx) else {
            return;
        };
        if Gesture::TreeMark.held(mods) {
            return shelf.tree.toggle_mark(row);
        }
        if Gesture::TreeRange.held(mods) {
            return shelf.tree.extend(row);
        }
        let keep = shelf.tree.is_marked(row) && shelf.tree.marked().len() > 1;
        if !keep {
            shelf.tree.select(row);
        }
        let marked = shelf.tree.marked();
        let paths = marked.iter().map(|node| node.path.clone()).collect();
        self.held = Some(Held::new(row, keep, paths));
        cx.grab(Grab::Carry);
    }

    fn wheel(&mut self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        let (page, line, now) = (self.page(&cx.seen()), cx.look().line() as f64, cx.now);
        if let Some(shelf) = self.shelf.get_mut(&(), cx) {
            let rows = shelf.rows(page);
            shelf.sight.wheel(wheel, line, rows, now);
        }
    }

    /// Колесо над шапкой и подвалом при показанном списке - его владельцу, как над самим списком
    /// (`WheelTarget::Panel` main).
    fn list_wheel(&self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        match self.panel.get(&()).and_then(|it| it.lists.last()) {
            Some(Part::Vcs) => cx.to(VcsMsg::Wheel(wheel)),
            Some(Part::Talk) => cx.to(TalkMsg::Wheel(wheel)),
            _ => {}
        }
    }

    /// Показать в дереве `path`: панель показана, каталоги над ним раскрыты, строка выбрана и
    /// видна, как только появится, и без клавиш у панели.
    fn show(&mut self, path: PathBuf, cx: &mut Cx<Self>) {
        let Some(shelf) = self.shelf.get(&()).filter(|it| opened(it)) else {
            return;
        };
        let root = shelf.tree.root().to_owned();
        if path == root || !path.starts_with(&root) {
            return;
        }
        self.close_list(cx);
        cx.to(LayoutMsg::ShowPanel);
        let open = |dir: &&Path| {
            shelf
                .row_of(dir)
                .is_some_and(|it| shelf.tree.nodes()[it].open)
        };
        let above = path.ancestors().take_while(|dir| *dir != root);
        let above = above.filter(|dir| !open(dir)).map(Path::to_owned);
        self.unfold.extend(above);
        if let Some(shelf) = self.choosing(cx) {
            shelf.tree.choose(path.clone());
            shelf.found = Some(path.clone());
        }
        self.seek = Some(path);
        self.unfold(cx);
        self.settle(cx);
    }
}

/// Открывает файл во вкладке; клавиши - ему.
fn open(path: PathBuf, aside: bool, cx: &mut Cx<Files>) {
    let how = How {
        aside,
        show: true,
        ..How::default()
    };
    cx.to(TextsMsg::Open {
        path,
        at: None,
        how,
    });
}

/// Меню и действия над выбранным.
impl Files {
    /// Меню действий `acts` в точке `at`, открытое нажатием в `source`.
    fn menu(acts: Vec<K>, at: Point, source: Source, cx: &mut Cx<Self>) {
        let act = Act::Menu;
        cx.to(PopupMsg::Menu {
            origin: Origin { act, source },
            at: TREE,
            anchor: Anchor::Point(at),
            acts,
            on: Vec::new(),
        });
    }

    /// Меню строки `row`: выделенная вместе с другими оставляет их, иначе выбирается одна.
    fn row_menu(&mut self, row: usize, at: Point, cx: &mut Cx<Self>) {
        let Some(shelf) = self.choosing(cx) else {
            return;
        };
        if !shelf.tree.is_marked(row) {
            shelf.tree.select(row);
        }
        let file = shelf.tree.nodes().get(row).is_some_and(|it| !it.dir);
        let clip = cx.see::<Clip>(&()).is_some();
        let on = |act: &K| match act {
            K::ListOpenAside => file,
            K::EditPaste => clip,
            _ => true,
        };
        let acts = ROW_MENU.into_iter().filter(on).chain(PATHS).collect();
        Self::menu(acts, at, Source::Row(row), cx);
    }

    /// Кнопка шапки.
    fn head(&mut self, spot: HeadSpot, cx: &mut Cx<Self>) {
        match spot {
            HeadSpot::Add => {
                let panel = self.panel.get(&());
                let button = panel.and_then(|panel| panel.button(spot, &cx.seen()));
                let Some(Rect { x, y, height, .. }) = button else {
                    return;
                };
                let (at, acts) = (
                    Point { x, y: y + height },
                    [K::TreeNewFile, K::TreeNewFolder],
                );
                Self::menu(acts.into(), at, Source::Head(spot), cx);
            }
            HeadSpot::Hide => cx.to(LayoutMsg::FlipPanel),
            HeadSpot::Segment(0) => self.close_list(cx),
            HeadSpot::Segment(_) => {
                let lists = self.panel.get(&()).map_or(&[][..], |it| &it.lists[..]);
                let act = panel::segment(lists, &cx.seen()).map(|it| it.act);
                if let Some(act) = act {
                    cx.act(Act::Key(act), Source::Head(spot), PANEL);
                }
            }
        }
    }

    /// Список на месте дерева закрывает его владелец.
    fn close_list(&self, cx: &mut Cx<Self>) {
        if let Some(&part) = self.panel.get(&()).and_then(|it| it.lists.last()) {
            let source = Source::Head(HeadSpot::Segment(0));
            cx.act(Act::Key(K::CommonCancel), source, listing(part));
        }
    }

    /// Каталог, в котором создаётся новое и куда вставляется: выбранный, каталог выбранного файла,
    /// корень.
    fn base(&self) -> Option<PathBuf> {
        let shelf = self.shelf.get(&()).filter(|it| opened(it))?;
        let root = shelf.tree.root();

        Some(match shelf.chosen() {
            Some(node) if node.dir => node.path.clone(),
            Some(node) => node.path.parent().unwrap_or(root).to_owned(),
            None => root.to_owned(),
        })
    }

    /// Поле имени нового файла или папки под строкой каталога: он раскрыт, под ней видны строки
    /// поля и ошибки.
    fn create(&mut self, folder: bool, cx: &mut Cx<Self>) {
        let Some(base) = self.base() else {
            return;
        };
        let (page, now) = (self.page(&cx.seen()), cx.now);
        let row = self.shelf.get(&()).and_then(|shelf| shelf.row_of(&base));
        match row {
            Some(row) => {
                let open = |shelf: &Shelf| shelf.tree.nodes()[row].open;
                if !self.shelf.get(&()).is_some_and(open) {
                    self.toggle(row, cx);
                }
                self.select(row, cx);
                self.show_chosen(page - 2.0, cx);
            }
            None => {
                if let Some(shelf) = self.shelf.get_mut(&(), cx) {
                    let (top, rows) = (shelf.sight.top(), shelf.rows(page));
                    shelf.sight.roll(-top, rows, now);
                }
            }
        }
        cx.to(FileOpsMsg::Create { base, folder });
    }

    fn act(&mut self, act: K, cx: &mut Cx<Self>) {
        let Some(shelf) = self.shelf.get(&()) else {
            return;
        };
        let marked = || -> Vec<PathBuf> {
            let marked = shelf.tree.marked();

            marked.iter().map(|node| node.path.clone()).collect()
        };
        match act {
            K::CommonCancel => {
                let page = self.page(&cx.seen());
                self.show_chosen(page, cx);
                cx.focus(EDITOR);
            }
            K::EditSelectAll => {
                if let Some(shelf) = self.choosing(cx) {
                    shelf.tree.mark_all();
                }
            }
            K::TreeNewFile | K::TreeNewFolder => self.create(act == K::TreeNewFolder, cx),
            K::TreeRename | K::TreeDelete => {
                if let Some(node) = shelf.chosen() {
                    let (path, dir) = (node.path.clone(), node.dir);
                    cx.to(match act {
                        K::TreeRename => FileOpsMsg::Rename { path, dir },
                        _ => FileOpsMsg::Trash { path, dir },
                    });
                }
            }
            K::EditUndo | K::EditRedo => cx.to(FileOpsMsg::Undo {
                back: act == K::EditUndo,
            }),
            K::EditCopy | K::EditCut => cx.to(FileOpsMsg::Clip {
                paths: marked(),
                cut: act == K::EditCut,
            }),
            K::EditPaste => {
                if let Some(dir) = self.base() {
                    cx.to(FileOpsMsg::Paste { dir });
                }
            }
            act => match PathForm::of_act(act) {
                Some(form) => {
                    let root = shelf.tree.root();
                    let lines: Vec<String> =
                        marked().iter().map(|path| form.of(path, root)).collect();
                    if !lines.is_empty() {
                        let said = Phrase::CopiedText(&lines.join(", ")).to_string();
                        cx.to(StatusMsg::Done(said));
                        cx.copy(lines.join("\n"));
                    }
                }
                None => self.walk(act, cx),
            },
        }
    }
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
            KeyRef::Stack(()) => self.follow_keys(cx),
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
