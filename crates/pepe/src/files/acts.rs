//! Меню и действия панели файлов: новый файл и директория, буфер файлов, корзина, копирование путей, закрытие
//! списка на месте дерева.

use std::path::PathBuf;

use pepe_lib::{editor::tabs::PathForm, infra::util::relative};
use pepe_ui::{
    draw::parts::FilesHeaderSpot,
    text::{Phrase, UiText, t},
};

use super::panel;
use super::tree::TreeState;
use super::view::{PANEL, PanelList, TREE, is_covered_by_list, panel_list_area};
use super::{Files, PATH_ACTIONS, ROW_MENU, has_project};
use crate::{
    exec::{
        Cx,
        input::{Action, HitSpot, KeyAction},
        view::{EDITOR, OpenCause, Point, Rect},
    },
    file_ops::{
        msg::FileOpsMsg,
        view::{FileClipboard, NameField},
    },
    layout::msg::LayoutMsg,
    popup::msg::{Anchor, MenuLabel, PopupMsg},
    search::msg::{GrepStart, SearchMsg},
    status::msg::StatusMsg,
    texts::msg::TextsMsg,
};

impl Files {
    /// Открывает у точки `at` меню действий, вызванное нажатием в `spot`.
    fn open_menu(
        (actions, labels): (Vec<KeyAction>, Vec<MenuLabel>),
        at: Point,
        spot: HitSpot,
        cx: &mut Cx<Self>,
    ) {
        let menu_action = Action::Menu;
        cx.send(PopupMsg::Menu {
            cause: OpenCause {
                action: menu_action,
                spot,
            },
            area: TREE,
            anchor: Anchor::Point(at),
            actions,
            enabled: Vec::new(),
            labels,
        });
    }

    /// Открывает меню строки `row`. Если она выделена вместе с другими, выделение остаётся, иначе
    /// выбирается она одна.
    pub(super) fn row_menu(&mut self, row: usize, at: Point, cx: &mut Cx<Self>) {
        let Some(tree_state) = self.tree_for_selection(cx) else {
            return;
        };
        if !tree_state.tree.is_marked(row) {
            tree_state.tree.select(row);
        }
        let node = tree_state.tree.nodes().get(row);
        let is_file = node.is_some_and(|it| !it.dir);
        let folder = node.filter(|it| it.dir);
        let labels = folder.map_or(Vec::new(), |node| {
            let path = relative(&node.path, tree_state.tree.root()).to_string_lossy();
            let label = |action, title, detail: String| MenuLabel {
                action,
                title: t(title).into(),
                detail,
            };
            let place = Phrase::DirectoryWithNested(&path).to_string();

            vec![
                label(KeyAction::FindProject, UiText::FindInFolder, place),
                label(
                    KeyAction::ReplaceProject,
                    UiText::ReplaceInFolder,
                    String::new(),
                ),
            ]
        });
        let has_clipboard = cx.read::<FileClipboard>(&()).is_some();
        let is_available = |action: &KeyAction| match action {
            KeyAction::ListOpenAside => is_file,
            KeyAction::FindProject | KeyAction::ReplaceProject => !is_file,
            KeyAction::EditPaste => has_clipboard,
            _ => true,
        };
        let actions = ROW_MENU
            .into_iter()
            .filter(is_available)
            .chain(PATH_ACTIONS)
            .collect();
        Self::open_menu((actions, labels), at, HitSpot::Row(row), cx);
    }

    pub(super) fn press_header_button(&mut self, spot: FilesHeaderSpot, cx: &mut Cx<Self>) {
        match spot {
            FilesHeaderSpot::Add => {
                let panel = self.panel.get(&());
                let button = panel.and_then(|panel| panel.button_rect(spot, &cx.views()));
                let Some(Rect { x, y, height, .. }) = button else {
                    return;
                };
                let (at, actions) = (
                    Point { x, y: y + height },
                    [KeyAction::TreeNewFile, KeyAction::TreeNewFolder],
                );
                let spot = HitSpot::FilesPanelHeader(spot);
                Self::open_menu((actions.into(), Vec::new()), at, spot, cx);
            }
            FilesHeaderSpot::Hide => cx.send(LayoutMsg::TogglePanel),
            FilesHeaderSpot::Segment(0) => self.close_lists(cx),
            FilesHeaderSpot::Segment(segment) => {
                let lists = self.panel.get(&()).map_or(&[][..], |it| &it.lists[..]);
                let action = panel::panel_tabs(lists, &cx.views())
                    .get(segment - 1)
                    .map(|it| it.act);
                if let Some(action) = action {
                    cx.act(Action::Key(action), HitSpot::FilesPanelHeader(spot), PANEL);
                }
            }
        }
    }

    /// Просит компоненты закрыть списки, показанные на месте дерева.
    pub(super) fn close_lists(&self, cx: &mut Cx<Self>) {
        let lists = self.panel.get(&()).map_or(&[][..], |it| &it.lists[..]);
        for &component in lists {
            let spot = HitSpot::FilesPanelHeader(FilesHeaderSpot::Segment(0));
            cx.act(
                Action::Key(KeyAction::CommonCancel),
                spot,
                panel_list_area(component),
            );
        }
    }

    /// Если открыта строка со своим списком, просит владельцев закрыть списки на месте дерева.
    pub(super) fn close_covered_lists(&self, cx: &mut Cx<Self>) {
        if !is_covered_by_list(&cx.views()) {
            return;
        }
        let views = cx.views();
        let lists = self.panel.get(&()).map_or(&[][..], |it| &it.lists[..]);
        for &component in lists.iter().filter(|component| {
            (views.read::<PanelList>(component)).is_some_and(|list| !list.is_tab)
        }) {
            cx.act(
                Action::Key(KeyAction::CommonCancel),
                HitSpot::Unnamed,
                panel_list_area(component),
            );
        }
    }

    /// Каталог, в котором создают новое и в который вставляют: выбранный, каталог выбранного файла
    /// или корень проекта.
    fn target_folder(&self) -> Option<PathBuf> {
        let tree_state = self.tree.get(&()).filter(|it| has_project(it))?;
        let root = tree_state.tree.root();

        Some(match tree_state.selected_node() {
            Some(node) if node.dir => node.path.clone(),
            Some(node) => node.path.parent().unwrap_or(root).to_owned(),
            None => root.to_owned(),
        })
    }

    /// Открывает поле имени новой директории. Оно стоит под строкой каталога, поэтому каталог
    /// раскрывается, а дерево прокручивается так, чтобы были видны поле и ошибка под ним.
    fn start_creating_folder(&mut self, cx: &mut Cx<Self>) {
        let Some(parent) = self.target_folder() else {
            return;
        };
        let (page, now) = (self.page(&cx.views()), cx.now);
        let row = self
            .tree
            .get(&())
            .and_then(|tree_state| tree_state.row_of(&parent));
        match row {
            Some(row) => {
                let is_open = |tree_state: &TreeState| tree_state.tree.nodes()[row].open;
                if !self.tree.get(&()).is_some_and(is_open) {
                    self.toggle(row, cx);
                }
                self.select(row, cx);
                self.scroll_to_selected(page - 2.0, cx);
            }
            None => {
                let name_field = cx.read::<NameField>(&());
                if let Some(tree_state) = self.tree.get_mut(&(), cx) {
                    let rows = tree_state.rows(page, name_field);
                    let top = tree_state.scroll.top();
                    tree_state.scroll.scroll_by(-top, rows, now);
                }
            }
        }
        cx.send(FileOpsMsg::CreateFolder { base: parent });
    }

    /// Поиск или замена по проекту: на директории - в ней, на файле - во всём проекте.
    fn search_project(&self, cause: OpenCause, replace: bool, cx: &mut Cx<Self>) {
        let node = self.tree.get(&()).and_then(|tree_state| {
            let folder = tree_state.selected_node().filter(|node| node.dir)?;

            Some(relative(&folder.path, tree_state.tree.root()).to_owned())
        });
        cx.send(SearchMsg::Grep {
            cause,
            replace,
            start: node.map_or(GrepStart::WholeProject, GrepStart::Directory),
        });
    }

    pub(super) fn run_action(&mut self, action: KeyAction, spot: HitSpot, cx: &mut Cx<Self>) {
        let Some(tree_state) = self.tree.get(&()) else {
            return;
        };
        let marked_paths = || -> Vec<PathBuf> {
            let marked_nodes = tree_state.tree.marked_nodes();

            marked_nodes.iter().map(|node| node.path.clone()).collect()
        };
        match action {
            KeyAction::CommonCancel => {
                let page = self.page(&cx.views());
                self.scroll_to_selected(page, cx);
                cx.focus(EDITOR);
            }
            KeyAction::EditSelectAll => {
                if let Some(tree_state) = self.tree_for_selection(cx) {
                    tree_state.tree.mark_all();
                }
            }
            KeyAction::FindProject | KeyAction::ReplaceProject => {
                let cause = OpenCause {
                    action: Action::Key(action),
                    spot,
                };
                self.search_project(cause, action == KeyAction::ReplaceProject, cx);
            }
            KeyAction::TreeNewFile => cx.send(TextsMsg::New {
                folder: self.target_folder(),
            }),
            KeyAction::TreeNewFolder => self.start_creating_folder(cx),
            KeyAction::TreeRename | KeyAction::TreeDelete => {
                if let Some(node) = tree_state.selected_node() {
                    let (path, is_dir) = (node.path.clone(), node.dir);
                    cx.send(match action {
                        KeyAction::TreeRename => FileOpsMsg::Rename { path, dir: is_dir },
                        _ => FileOpsMsg::Trash { path, dir: is_dir },
                    });
                }
            }
            KeyAction::EditUndo => cx.send(FileOpsMsg::Undo),
            KeyAction::EditRedo => cx.send(FileOpsMsg::Redo),
            KeyAction::EditCopy | KeyAction::EditCut => cx.send(FileOpsMsg::Clip {
                paths: marked_paths(),
                is_cut: action == KeyAction::EditCut,
            }),
            KeyAction::EditPaste => {
                if let Some(dir) = self.target_folder() {
                    cx.send(FileOpsMsg::Paste { dir });
                }
            }
            action => match PathForm::of_act(action) {
                Some(form) => {
                    let root = tree_state.tree.root();
                    let lines: Vec<String> = marked_paths()
                        .iter()
                        .map(|path| form.format(path, root))
                        .collect();
                    if !lines.is_empty() {
                        let report = Phrase::CopiedText(&lines.join(", ")).to_string();
                        cx.send(StatusMsg::Done(report));
                        cx.copy(lines.join("\n"));
                    }
                }
                None => self.move_in_tree(action, cx),
            },
        }
    }
}
