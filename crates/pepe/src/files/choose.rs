//! Выбор строк дерева, раскрытие, шаги клавишами, открытие файлов.

use super::drag::PressedRows;
use super::tree::{TreeState, page};
use super::view::TREE;
use super::{Files, has_project};
use crate::{
    claude_chats::msg::ClaudeChatsMsg,
    exec::{
        ComponentId, Cx, ViewReader,
        input::{KeyAction, PointerCapture},
        view::{HeldModifiers, Point},
    },
    file_ops::view::NameField,
    layout::msg::LayoutMsg,
    texts::msg::{OpenParams, TextsMsg},
    vcs::msg::VcsMsg,
    widget::list::step,
};
use pepe_lib::keymap::Gesture;
use std::{
    path::{Path, PathBuf},
    time::Instant,
};
use winit::event::{MouseScrollDelta, TouchPhase};

/// Выбор и раскрытие.
impl Files {
    /// Сколько строк дерева видно.
    pub(super) fn page(&self, views: &ViewReader) -> f64 {
        let place = views.place(&TREE);

        place.map_or(0.0, |(_, place)| page(place.rect.height, views.style()))
    }

    /// Строка дерева в точке `at` окна.
    pub(super) fn row_at(&self, at: Point, cx: &Cx<Self>) -> Option<usize> {
        self.row_under(at, cx.now, &cx.views())
    }

    pub(super) fn row_under(&self, at: Point, now: Instant, views: &ViewReader) -> Option<usize> {
        let place = views.place(&TREE)?.1.rect;
        let naming = views.read::<NameField>(&());
        let inside = Point {
            x: at.x - place.x,
            y: at.y - place.y,
        };
        let shelf = self.tree.get(&())?;

        shelf.under(inside, place.area(), naming, (views.style(), now))
    }

    /// Выбор меняет пользователь: ждавшее своих строк больше не выберется.
    pub(super) fn tree_for_selection(&mut self, cx: &mut Cx<Self>) -> Option<&mut TreeState> {
        self.pending_selection.clear();

        self.tree.get_mut(&(), cx)
    }

    pub(super) fn select(&mut self, row: usize, cx: &mut Cx<Self>) {
        if let Some(shelf) = self.tree_for_selection(cx) {
            shelf.tree.select(row);
        }
    }

    /// Выбранная строка видна; плавная прокрутка колесом прервана.
    pub(super) fn scroll_to_selected(&mut self, page: f64, cx: &mut Cx<Self>) {
        let now = cx.now;
        if let Some(shelf) = self.tree.get_mut(&(), cx) {
            let rows = shelf.rows(page);
            match shelf.tree.selected() {
                Some(row) => shelf.scroll.show(row, rows, now),
                None => shelf.scroll.scroll_by(0.0, rows, now),
            }
        }
    }

    /// Каталог строки `row` раскрывается и читается или сворачивается.
    pub(super) fn toggle(&mut self, row: usize, cx: &mut Cx<Self>) {
        let (page, now) = (self.page(&cx.views()), cx.now);
        let Some(shelf) = self.tree.get_mut(&(), cx) else {
            return;
        };
        let dir = shelf.tree.toggle(row).map(Path::to_owned);
        let rows = shelf.rows(page);
        shelf.scroll.scroll_by(0.0, rows, now);
        if let Some(dir) = dir {
            self.read_dir(dir, true, cx);
        }
    }

    /// Каталог строки `row` раскрывается или сворачивается, файл открывается.
    pub(super) fn enter(&mut self, row: usize, cx: &mut Cx<Self>) {
        let node = self.tree.get(&()).and_then(|it| it.tree.nodes().get(row));
        match node {
            Some(node) if node.dir => self.toggle(row, cx),
            Some(node) => open(node.path.clone(), false, cx),
            None => {}
        }
    }

    /// Выбранный файл - в соседнюю панель редактора.
    fn open_in_other_pane(&self, cx: &mut Cx<Self>) {
        let chosen = self.tree.get(&()).and_then(TreeState::selected_node);
        if let Some(node) = chosen.filter(|node| !node.dir) {
            open(node.path.clone(), true, cx);
        }
    }

    /// Клавиша дерева: ход по строкам, выделение с Shift, раскрытие, открытие; выбранная строка
    /// видна.
    pub(super) fn handle_tree_key(&mut self, act: KeyAction, cx: &mut Cx<Self>) {
        let page = self.page(&cx.views());
        let Some(shelf) = self.tree.get(&()) else {
            return;
        };
        let (row, rows) = (shelf.tree.selected(), shelf.rows(page.max(1.0)));
        // Без выбранной строки любая клавиша списка выбирает первую.
        let to = step(act, row.unwrap_or(0), rows, true, |_| false);
        let to = to.map(|to| if row.is_some() { to } else { 0 });
        let folder = shelf
            .selected_node()
            .filter(|node| node.dir)
            .map(|node| node.open);
        let extends = matches!(act, KeyAction::ListExtendUp | KeyAction::ListExtendDown);
        match (act, row) {
            _ if let Some(to) = to => {
                if let Some(shelf) = self.tree_for_selection(cx) {
                    match extends {
                        true => shelf.tree.extend(to),
                        false => shelf.tree.select(to),
                    }
                }
            }
            (KeyAction::ListOpenAside, Some(_)) => return self.open_in_other_pane(cx),
            (KeyAction::ListAccept, Some(row)) => self.enter(row, cx),
            // Вправо: свёрнутый каталог раскрывается, с раскрытого выбор идёт внутрь.
            (KeyAction::TreeExpand, Some(row)) if folder == Some(false) => self.enter(row, cx),
            (KeyAction::TreeExpand, Some(row)) if shelf.tree.parent(row + 1) == Some(row) => {
                self.select(row + 1, cx);
            }
            // Влево: раскрытый каталог сворачивается, с остальных строк выбор идёт на их каталог.
            (KeyAction::TreeCollapse, Some(row)) if folder == Some(true) => self.enter(row, cx),
            (KeyAction::TreeCollapse, Some(row)) => {
                if let Some(parent) = shelf.tree.parent(row) {
                    self.select(parent, cx);
                }
            }
            _ => return,
        }
        self.scroll_to_selected(page, cx);
    }

    /// Нажата строка `row`: Ctrl - отметка, Shift - выделение до неё, иначе её и выделенное с ней
    /// можно перетащить.
    pub(super) fn press(&mut self, row: usize, cx: &mut Cx<Self>) {
        let mods = cx.read::<HeldModifiers>(&()).copied().unwrap_or_default();
        let Some(shelf) = self.tree_for_selection(cx) else {
            return;
        };
        if Gesture::TreeMark.is_held(mods) {
            return shelf.tree.toggle_mark(row);
        }
        if Gesture::TreeRange.is_held(mods) {
            return shelf.tree.extend(row);
        }
        let keep = shelf.tree.is_marked(row) && shelf.tree.marked_nodes().len() > 1;
        if !keep {
            shelf.tree.select(row);
        }
        let marked = shelf.tree.marked_nodes();
        let paths = marked.iter().map(|node| node.path.clone()).collect();
        self.pressed_rows = Some(PressedRows::new(row, keep, paths));
        cx.capture_pointer(PointerCapture::DragItem);
    }

    pub(super) fn wheel(&mut self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        let (page, line, now) = (self.page(&cx.views()), cx.style().line() as f64, cx.now);
        if let Some(shelf) = self.tree.get_mut(&(), cx) {
            let rows = shelf.rows(page);
            shelf.scroll.wheel(wheel, line, rows, now);
        }
    }

    /// Колесо над шапкой и подвалом при показанном списке - его владельцу, как над самим списком.
    pub(super) fn list_wheel(&self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        match self.panel.get(&()).and_then(|it| it.lists.last()) {
            Some(ComponentId::Vcs) => cx.send(VcsMsg::Wheel(wheel)),
            Some(ComponentId::ClaudeChats) => cx.send(ClaudeChatsMsg::Wheel(wheel)),
            _ => {}
        }
    }

    /// Показать в дереве `path`: панель показана, каталоги над ним раскрыты, строка выбрана и
    /// видна, как только появится, и без фокуса у панели.
    pub(super) fn reveal(&mut self, path: PathBuf, cx: &mut Cx<Self>) {
        let Some(shelf) = self.tree.get(&()).filter(|it| has_project(it)) else {
            return;
        };
        let root = shelf.tree.root().to_owned();
        if path == root || !path.starts_with(&root) {
            return;
        }
        self.close_list(cx);
        cx.send(LayoutMsg::ExpandPanel);
        let open = |dir: &&Path| {
            shelf
                .row_of(dir)
                .is_some_and(|it| shelf.tree.nodes()[it].open)
        };
        let above = path.ancestors().take_while(|dir| *dir != root);
        let above = above.filter(|dir| !open(dir)).map(Path::to_owned);
        self.folders_to_expand.extend(above);
        if let Some(shelf) = self.tree_for_selection(cx) {
            shelf.tree.choose(path.clone());
            shelf.revealed_path = Some(path.clone());
        }
        self.scroll_target = Some(path);
        self.expand_pending(cx);
        self.apply_pending_selection(cx);
    }
}

/// Открывает файл во вкладке; фокус - ему.
fn open(path: PathBuf, aside: bool, cx: &mut Cx<Files>) {
    let how = OpenParams {
        in_other_pane: aside,
        show: true,
        ..OpenParams::default()
    };
    cx.send(TextsMsg::Open {
        path,
        at: None,
        how,
    });
}
