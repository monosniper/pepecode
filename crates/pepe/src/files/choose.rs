//! Выбор строк дерева клавишами и указателем, раскрытие каталогов, открытие файлов.

use super::drag::PressedRows;
use super::marks;
use super::tree::{TreeState, page, tree_edit};
use super::view::TREE;
use super::{Files, has_project};
use crate::{
    changes::msg::ChangesMsg,
    claude_chats::msg::ClaudeChatsMsg,
    exec::{
        ComponentId, Cx, ViewReader,
        input::{KeyAction, PointerCapture, TooltipContent, TooltipText},
        view::{HeldModifiers, Point, Rect},
    },
    file_ops::view::NameField,
    layout::msg::LayoutMsg,
    texts::msg::{OpenParams, TextsMsg},
    vcs::msg::VcsMsg,
    widget::list::step,
};
use pepe_lib::keymap::Gesture;
use pepe_ui::git_status::SubmoduleState;
use std::{
    path::{Path, PathBuf},
    time::Instant,
};
use winit::event::{MouseScrollDelta, TouchPhase};

impl Files {
    /// Сколько строк дерева помещается в панель.
    pub(super) fn page(&self, views: &ViewReader) -> f64 {
        let tree_place = views.place(&TREE);

        tree_place.map_or(0.0, |(_, place)| page(place.rect.height, views.style()))
    }

    pub(super) fn row_at(&self, at: Point, cx: &Cx<Self>) -> Option<usize> {
        self.row_under(at, cx.now, &cx.views())
    }

    pub(super) fn row_under(&self, at: Point, now: Instant, views: &ViewReader) -> Option<usize> {
        let tree_rect = views.place(&TREE)?.1.rect;
        let name_field = views.read::<NameField>(&());
        let point = Point {
            x: at.x - tree_rect.x,
            y: at.y - tree_rect.y,
        };
        let tree_state = self.tree.get(&())?;

        tree_state.row_at(point, tree_rect.area(), name_field, (views.style(), now))
    }

    /// Подсказка с полным текстом ошибки имени, если она под точкой `at`: в строке дерева длинная
    /// ошибка обрезана.
    pub(super) fn name_error_tooltip(
        &self,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<TooltipContent> {
        let tree_rect = views.place(&TREE)?.1.rect;
        let point = Point {
            x: at.x - tree_rect.x,
            y: at.y - tree_rect.y,
        };
        let name_field = views.read::<NameField>(&());
        let look = (views.style(), now);
        let (error, rect) =
            (self.tree.get(&())?).error_at(point, tree_rect.area(), name_field, look)?;

        Some(TooltipContent {
            text: TooltipText::Text(error.into()),
            anchor: Rect {
                x: tree_rect.x + rect.x,
                y: tree_rect.y + rect.y,
                ..rect
            },
        })
    }

    /// Дерево для смены выбора пользователем: пути, ждавшие своих строк, больше не выберутся.
    pub(super) fn tree_for_selection(&mut self, cx: &mut Cx<Self>) -> Option<&mut TreeState> {
        self.pending_selection.clear();

        self.tree.get_mut(&(), cx)
    }

    pub(super) fn select(&mut self, row: usize, cx: &mut Cx<Self>) {
        if let Some(tree_state) = self.tree_for_selection(cx) {
            tree_state.tree.select(row);
        }
    }

    /// Прокручивает дерево к выбранной строке и прерывает плавную прокрутку колесом.
    pub(super) fn scroll_to_selected(&mut self, page: f64, cx: &mut Cx<Self>) {
        let (now, name_field) = (cx.now, cx.read::<NameField>(&()));
        if let Some(tree_state) = self.tree.get_mut(&(), cx) {
            let rows = tree_state.rows(page, name_field);
            match tree_state.tree.selected() {
                Some(row) => tree_state.scroll.show(row, rows, now),
                None => tree_state.scroll.scroll_by(0.0, rows, now),
            }
        }
    }

    /// Прокручивает дерево к ошибке под полем имени: у последней строки она появляется за краем.
    pub(super) fn show_name_error(&mut self, cx: &mut Cx<Self>) {
        let name_field = cx.read::<NameField>(&());
        if name_field.is_none_or(|it| it.error.is_none()) {
            return;
        }
        let (page, now) = (self.page(&cx.views()), cx.now);
        let row = (self.tree.get(&())).and_then(|it| Some(tree_edit(&it.tree, name_field)?.at));
        if let Some((row, tree_state)) = row.zip(self.tree.get_mut(&(), cx)) {
            let rows = tree_state.rows(page, name_field);
            tree_state.scroll.show(row + 1, rows, now);
        }
    }

    /// Раскрывает и читает либо сворачивает каталог строки `row`.
    pub(super) fn toggle(&mut self, row: usize, cx: &mut Cx<Self>) {
        let (page, now) = (self.page(&cx.views()), cx.now);
        let name_field = cx.read::<NameField>(&());
        let views = cx.views();
        let is_empty_submodule = |node: &pepe_core::Node| {
            let submodule = marks::submodule(&node.path, &views);

            !node.open && submodule.is_some_and(|it| it.state() == SubmoduleState::Missing)
        };
        let node = (self.tree.get(&())).and_then(|it| it.tree.nodes().get(row));
        // В нескачанном подмодуле раскрывать нечего.
        if node.is_some_and(is_empty_submodule) {
            return;
        }
        let Some(tree_state) = self.tree.get_mut(&(), cx) else {
            return;
        };
        let dir = tree_state.tree.toggle(row).map(Path::to_owned);
        let rows = tree_state.rows(page, name_field);
        tree_state.scroll.scroll_by(0.0, rows, now);
        if let Some(dir) = dir {
            self.read_dir(dir, true, cx);
        }
    }

    /// Раскрывает или сворачивает каталог строки `row`, а файл открывает.
    pub(super) fn activate_row(&mut self, row: usize, cx: &mut Cx<Self>) {
        let node = self.tree.get(&()).and_then(|it| it.tree.nodes().get(row));
        match node {
            Some(node) if node.dir => self.toggle(row, cx),
            Some(node) => open_file(node.path.clone(), false, cx),
            None => {}
        }
    }

    /// Открывает выбранный файл в соседней панели редактора.
    fn open_in_other_pane(&self, cx: &mut Cx<Self>) {
        let selected = self.tree.get(&()).and_then(TreeState::selected_node);
        if let Some(node) = selected.filter(|node| !node.dir) {
            open_file(node.path.clone(), true, cx);
        }
    }

    /// Исполняет клавишу дерева: переход по строкам, выделение с Shift, раскрытие, открытие. Затем
    /// прокручивает к выбранной строке.
    pub(super) fn move_in_tree(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let page = self.page(&cx.views());
        let Some(tree_state) = self.tree.get(&()) else {
            return;
        };
        let (row, rows) = (
            tree_state.tree.selected(),
            tree_state.node_rows(page.max(1.0)),
        );
        // Без выбранной строки любая клавиша списка выбирает первую.
        let target = step(action, row.unwrap_or(0), rows, true, |_| false);
        let target = target.map(|target| if row.is_some() { target } else { 0 });
        let is_folder_open = tree_state
            .selected_node()
            .filter(|node| node.dir)
            .map(|node| node.open);
        let extends_selection =
            matches!(action, KeyAction::ListExtendUp | KeyAction::ListExtendDown);
        match (action, row) {
            _ if let Some(target) = target => {
                if let Some(tree_state) = self.tree_for_selection(cx) {
                    match extends_selection {
                        true => tree_state.tree.extend(target),
                        false => tree_state.tree.select(target),
                    }
                }
            }
            (KeyAction::ListOpenAside, Some(_)) => return self.open_in_other_pane(cx),
            (KeyAction::ListAccept, Some(row)) => self.activate_row(row, cx),
            // Вправо: свёрнутый каталог раскрывается, а из раскрытого выбор переходит на первую
            // строку в нём.
            (KeyAction::TreeExpand, Some(row)) if is_folder_open == Some(false) => {
                self.activate_row(row, cx)
            }
            (KeyAction::TreeExpand, Some(row)) if tree_state.tree.parent(row + 1) == Some(row) => {
                self.select(row + 1, cx);
            }
            // Влево: раскрытый каталог сворачивается, а с любой другой строки выбор переходит на её
            // каталог.
            (KeyAction::TreeCollapse, Some(row)) if is_folder_open == Some(true) => {
                self.activate_row(row, cx)
            }
            (KeyAction::TreeCollapse, Some(row)) => {
                if let Some(parent) = tree_state.tree.parent(row) {
                    self.select(parent, cx);
                }
            }
            _ => return,
        }
        self.scroll_to_selected(page, cx);
    }

    /// Нажатие на строку `row`: с Ctrl отмечает её, с Shift выделяет всё до неё, без них выбирает,
    /// и дальше её вместе с выделенными можно перетащить.
    pub(super) fn press_row(&mut self, row: usize, cx: &mut Cx<Self>) {
        let modifiers = cx.read::<HeldModifiers>(&()).copied().unwrap_or_default();
        let Some(tree_state) = self.tree_for_selection(cx) else {
            return;
        };
        if Gesture::TreeMark.is_held(modifiers) {
            return tree_state.tree.toggle_mark(row);
        }
        if Gesture::TreeRange.is_held(modifiers) {
            return tree_state.tree.extend(row);
        }
        let keeps_marks =
            tree_state.tree.is_marked(row) && tree_state.tree.marked_nodes().len() > 1;
        if !keeps_marks {
            tree_state.tree.select(row);
        }
        let marked_nodes = tree_state.tree.marked_nodes();
        let paths = marked_nodes.iter().map(|node| node.path.clone()).collect();
        self.pressed_rows = Some(PressedRows::new(row, keeps_marks, paths));
        cx.capture_pointer(PointerCapture::DragItem);
    }

    pub(super) fn wheel(&mut self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        let (page, line_height, now) = (self.page(&cx.views()), cx.style().line() as f64, cx.now);
        let name_field = cx.read::<NameField>(&());
        if let Some(tree_state) = self.tree.get_mut(&(), cx) {
            let rows = tree_state.rows(page, name_field);
            tree_state.scroll.wheel(wheel, line_height, rows, now);
        }
    }

    /// Колесо над шапкой или подвалом, когда вместо дерева показан список: передаёт прокрутку его
    /// владельцу.
    pub(super) fn list_wheel(&self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        match self.panel.get(&()).and_then(|it| it.lists.last()) {
            Some(ComponentId::Vcs) => cx.send(VcsMsg::Wheel(wheel)),
            Some(ComponentId::ClaudeChats) => cx.send(ClaudeChatsMsg::Wheel(wheel)),
            Some(ComponentId::Changes) => cx.send(ChangesMsg::Wheel(wheel)),
            _ => {}
        }
    }

    /// Показывает `path` в дереве: раскрывает панель и каталоги над ним, выбирает его строку и
    /// прокручивает к ней, как только она появится. Фокус не меняется.
    pub(super) fn reveal(&mut self, path: PathBuf, cx: &mut Cx<Self>) {
        let Some(tree_state) = self.tree.get(&()).filter(|it| has_project(it)) else {
            return;
        };
        let root = tree_state.tree.root().to_owned();
        if path == root || !path.starts_with(&root) {
            return;
        }
        self.close_lists(cx);
        cx.send(LayoutMsg::ExpandPanel);
        let is_open = |dir: &&Path| {
            tree_state
                .row_of(dir)
                .is_some_and(|row| tree_state.tree.nodes()[row].open)
        };
        let closed_folders = path.ancestors().take_while(|dir| *dir != root);
        let closed_folders = closed_folders
            .filter(|dir| !is_open(dir))
            .map(Path::to_owned);
        self.folders_to_expand.extend(closed_folders);
        if let Some(tree_state) = self.tree_for_selection(cx) {
            tree_state.tree.choose(path.clone());
            tree_state.revealed_path = Some(path.clone());
        }
        self.scroll_target = Some(path);
        self.expand_pending(cx);
        self.apply_pending_selection(cx);
    }
}

/// Открывает файл во вкладке и ставит в неё фокус.
fn open_file(path: PathBuf, is_aside: bool, cx: &mut Cx<Files>) {
    let params = OpenParams {
        in_other_pane: is_aside,
        show: true,
        ..OpenParams::default()
    };
    cx.send(TextsMsg::Open {
        path,
        at: None,
        params,
    });
}
