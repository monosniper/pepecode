//! Меню и действия над выбранным: создание, пути, закрытие списка.

use std::path::PathBuf;

use pepe_lib::editor::tabs::PathForm;
use pepe_ui::{draw::pen::FilesHeaderSpot, text::Phrase};

use super::panel;
use super::tree::TreeState;
use super::view::{PANEL, PanelList, TREE, is_covered_by_list, panel_list_area};
use super::{Files, PATH_ACTIONS, ROW_MENU, has_project};
use crate::{
    exec::{
        Cx,
        input::{Action, InputSource, KeyAction},
        view::{EDITOR, Origin, Point, Rect},
    },
    file_ops::{msg::FileOpsMsg, view::FileClipboard},
    layout::msg::LayoutMsg,
    popup::msg::{Anchor, PopupMsg},
    status::msg::StatusMsg,
};

/// Меню и действия над выбранным.
impl Files {
    /// Меню действий `acts` в точке `at`, открытое нажатием в `source`.
    fn menu(acts: Vec<KeyAction>, at: Point, source: InputSource, cx: &mut Cx<Self>) {
        let act = Action::Menu;
        cx.send(PopupMsg::Menu {
            origin: Origin {
                action: act,
                source,
            },
            area: TREE,
            anchor: Anchor::Point(at),
            acts,
            enabled: Vec::new(),
        });
    }

    /// Меню строки `row`: выделенная вместе с другими оставляет их, иначе выбирается одна.
    pub(super) fn row_menu(&mut self, row: usize, at: Point, cx: &mut Cx<Self>) {
        let Some(shelf) = self.tree_for_selection(cx) else {
            return;
        };
        if !shelf.tree.is_marked(row) {
            shelf.tree.select(row);
        }
        let file = shelf.tree.nodes().get(row).is_some_and(|it| !it.dir);
        let clip = cx.read::<FileClipboard>(&()).is_some();
        let on = |act: &KeyAction| match act {
            KeyAction::ListOpenAside => file,
            KeyAction::EditPaste => clip,
            _ => true,
        };
        let acts = ROW_MENU
            .into_iter()
            .filter(on)
            .chain(PATH_ACTIONS)
            .collect();
        Self::menu(acts, at, InputSource::Row(row), cx);
    }

    /// Кнопка шапки.
    pub(super) fn press_header_button(&mut self, spot: FilesHeaderSpot, cx: &mut Cx<Self>) {
        match spot {
            FilesHeaderSpot::Add => {
                let panel = self.panel.get(&());
                let button = panel.and_then(|panel| panel.button(spot, &cx.views()));
                let Some(Rect { x, y, height, .. }) = button else {
                    return;
                };
                let (at, acts) = (
                    Point { x, y: y + height },
                    [KeyAction::TreeNewFile, KeyAction::TreeNewFolder],
                );
                Self::menu(acts.into(), at, InputSource::FilesPanelHeader(spot), cx);
            }
            FilesHeaderSpot::Hide => cx.send(LayoutMsg::TogglePanel),
            FilesHeaderSpot::Segment(0) => self.close_list(cx),
            FilesHeaderSpot::Segment(_) => {
                let lists = self.panel.get(&()).map_or(&[][..], |it| &it.lists[..]);
                let act = panel::panel_tab(lists, &cx.views()).map(|it| it.act);
                if let Some(act) = act {
                    cx.act(Action::Key(act), InputSource::FilesPanelHeader(spot), PANEL);
                }
            }
        }
    }

    /// Список на месте дерева закрывает его владелец.
    pub(super) fn close_list(&self, cx: &mut Cx<Self>) {
        if let Some(&part) = self.panel.get(&()).and_then(|it| it.lists.last()) {
            let source = InputSource::FilesPanelHeader(FilesHeaderSpot::Segment(0));
            cx.act(
                Action::Key(KeyAction::CommonCancel),
                source,
                panel_list_area(part),
            );
        }
    }

    /// Открыта строка со своим списком: показанные списки закрывают их владельцы.
    pub(super) fn close_covered(&self, cx: &mut Cx<Self>) {
        if !is_covered_by_list(&cx.views()) {
            return;
        }
        let seen = cx.views();
        let lists = self.panel.get(&()).map_or(&[][..], |it| &it.lists[..]);
        for &part in lists
            .iter()
            .filter(|part| seen.read::<PanelList>(part).is_some())
        {
            cx.act(
                Action::Key(KeyAction::CommonCancel),
                InputSource::Unnamed,
                panel_list_area(part),
            );
        }
    }

    /// Каталог, в котором создаётся новое и куда вставляется: выбранный, каталог выбранного файла,
    /// корень.
    fn target_folder(&self) -> Option<PathBuf> {
        let shelf = self.tree.get(&()).filter(|it| has_project(it))?;
        let root = shelf.tree.root();

        Some(match shelf.selected_node() {
            Some(node) if node.dir => node.path.clone(),
            Some(node) => node.path.parent().unwrap_or(root).to_owned(),
            None => root.to_owned(),
        })
    }

    /// Поле имени нового файла или папки под строкой каталога: он раскрыт, под ней видны строки
    /// поля и ошибки.
    fn create(&mut self, folder: bool, cx: &mut Cx<Self>) {
        let Some(base) = self.target_folder() else {
            return;
        };
        let (page, now) = (self.page(&cx.views()), cx.now);
        let row = self.tree.get(&()).and_then(|shelf| shelf.row_of(&base));
        match row {
            Some(row) => {
                let open = |shelf: &TreeState| shelf.tree.nodes()[row].open;
                if !self.tree.get(&()).is_some_and(open) {
                    self.toggle(row, cx);
                }
                self.select(row, cx);
                self.scroll_to_selected(page - 2.0, cx);
            }
            None => {
                if let Some(shelf) = self.tree.get_mut(&(), cx) {
                    let (top, rows) = (shelf.scroll.top(), shelf.rows(page));
                    shelf.scroll.scroll_by(-top, rows, now);
                }
            }
        }
        cx.send(FileOpsMsg::Create { base, folder });
    }

    pub(super) fn act(&mut self, act: KeyAction, cx: &mut Cx<Self>) {
        let Some(shelf) = self.tree.get(&()) else {
            return;
        };
        let marked = || -> Vec<PathBuf> {
            let marked = shelf.tree.selected_nodes();

            marked.iter().map(|node| node.path.clone()).collect()
        };
        match act {
            KeyAction::CommonCancel => {
                let page = self.page(&cx.views());
                self.scroll_to_selected(page, cx);
                cx.focus(EDITOR);
            }
            KeyAction::EditSelectAll => {
                if let Some(shelf) = self.tree_for_selection(cx) {
                    shelf.tree.mark_all();
                }
            }
            KeyAction::TreeNewFile | KeyAction::TreeNewFolder => {
                self.create(act == KeyAction::TreeNewFolder, cx)
            }
            KeyAction::TreeRename | KeyAction::TreeDelete => {
                if let Some(node) = shelf.selected_node() {
                    let (path, dir) = (node.path.clone(), node.dir);
                    cx.send(match act {
                        KeyAction::TreeRename => FileOpsMsg::Rename { path, dir },
                        _ => FileOpsMsg::Trash { path, dir },
                    });
                }
            }
            KeyAction::EditUndo | KeyAction::EditRedo => cx.send(FileOpsMsg::Undo {
                undo: act == KeyAction::EditUndo,
            }),
            KeyAction::EditCopy | KeyAction::EditCut => cx.send(FileOpsMsg::Clip {
                paths: marked(),
                cut: act == KeyAction::EditCut,
            }),
            KeyAction::EditPaste => {
                if let Some(dir) = self.target_folder() {
                    cx.send(FileOpsMsg::Paste { dir });
                }
            }
            act => match PathForm::of_act(act) {
                Some(form) => {
                    let root = shelf.tree.root();
                    let lines: Vec<String> = marked()
                        .iter()
                        .map(|path| form.format(path, root))
                        .collect();
                    if !lines.is_empty() {
                        let said = Phrase::CopiedText(&lines.join(", ")).to_string();
                        cx.send(StatusMsg::Done(said));
                        cx.copy(lines.join("\n"));
                    }
                }
                None => self.handle_tree_key(act, cx),
            },
        }
    }
}
