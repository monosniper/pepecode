//! Меню и действия над выбранным: создание, пути, закрытие списка.

use std::path::PathBuf;

use pepe_lib::editor::tabs::PathForm;
use pepe_ui::{draw::pen::HeadSpot, text::Phrase};

use super::panel;
use super::shelf::Shelf;
use super::view::{PANEL, PanelList, TREE, covered, listing};
use super::{Files, PATHS, ROW_MENU, opened};
use crate::{
    exec::{
        Cx,
        input::{Action, InputSource, K},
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
    fn menu(acts: Vec<K>, at: Point, source: InputSource, cx: &mut Cx<Self>) {
        let act = Action::Menu;
        cx.send(PopupMsg::Menu {
            origin: Origin {
                action: act,
                source,
            },
            at: TREE,
            anchor: Anchor::Point(at),
            acts,
            on: Vec::new(),
        });
    }

    /// Меню строки `row`: выделенная вместе с другими оставляет их, иначе выбирается одна.
    pub(super) fn row_menu(&mut self, row: usize, at: Point, cx: &mut Cx<Self>) {
        let Some(shelf) = self.choosing(cx) else {
            return;
        };
        if !shelf.tree.is_marked(row) {
            shelf.tree.select(row);
        }
        let file = shelf.tree.nodes().get(row).is_some_and(|it| !it.dir);
        let clip = cx.read::<FileClipboard>(&()).is_some();
        let on = |act: &K| match act {
            K::ListOpenAside => file,
            K::EditPaste => clip,
            _ => true,
        };
        let acts = ROW_MENU.into_iter().filter(on).chain(PATHS).collect();
        Self::menu(acts, at, InputSource::Row(row), cx);
    }

    /// Кнопка шапки.
    pub(super) fn head(&mut self, spot: HeadSpot, cx: &mut Cx<Self>) {
        match spot {
            HeadSpot::Add => {
                let panel = self.panel.get(&());
                let button = panel.and_then(|panel| panel.button(spot, &cx.views()));
                let Some(Rect { x, y, height, .. }) = button else {
                    return;
                };
                let (at, acts) = (
                    Point { x, y: y + height },
                    [K::TreeNewFile, K::TreeNewFolder],
                );
                Self::menu(acts.into(), at, InputSource::FilesPanelHeader(spot), cx);
            }
            HeadSpot::Hide => cx.send(LayoutMsg::FlipPanel),
            HeadSpot::Segment(0) => self.close_list(cx),
            HeadSpot::Segment(_) => {
                let lists = self.panel.get(&()).map_or(&[][..], |it| &it.lists[..]);
                let act = panel::segment(lists, &cx.views()).map(|it| it.act);
                if let Some(act) = act {
                    cx.act(Action::Key(act), InputSource::FilesPanelHeader(spot), PANEL);
                }
            }
        }
    }

    /// Список на месте дерева закрывает его владелец.
    pub(super) fn close_list(&self, cx: &mut Cx<Self>) {
        if let Some(&part) = self.panel.get(&()).and_then(|it| it.lists.last()) {
            let source = InputSource::FilesPanelHeader(HeadSpot::Segment(0));
            cx.act(Action::Key(K::CommonCancel), source, listing(part));
        }
    }

    /// Открыта строка со своим списком: показанные списки закрывают их владельцы.
    pub(super) fn close_covered(&self, cx: &mut Cx<Self>) {
        if !covered(&cx.views()) {
            return;
        }
        let seen = cx.views();
        let lists = self.panel.get(&()).map_or(&[][..], |it| &it.lists[..]);
        for &part in lists
            .iter()
            .filter(|part| seen.read::<PanelList>(part).is_some())
        {
            cx.act(
                Action::Key(K::CommonCancel),
                InputSource::Unnamed,
                listing(part),
            );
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
        let (page, now) = (self.page(&cx.views()), cx.now);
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
                    shelf.sight.scroll_by(-top, rows, now);
                }
            }
        }
        cx.send(FileOpsMsg::Create { base, folder });
    }

    pub(super) fn act(&mut self, act: K, cx: &mut Cx<Self>) {
        let Some(shelf) = self.shelf.get(&()) else {
            return;
        };
        let marked = || -> Vec<PathBuf> {
            let marked = shelf.tree.marked();

            marked.iter().map(|node| node.path.clone()).collect()
        };
        match act {
            K::CommonCancel => {
                let page = self.page(&cx.views());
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
                    cx.send(match act {
                        K::TreeRename => FileOpsMsg::Rename { path, dir },
                        _ => FileOpsMsg::Trash { path, dir },
                    });
                }
            }
            K::EditUndo | K::EditRedo => cx.send(FileOpsMsg::Undo {
                back: act == K::EditUndo,
            }),
            K::EditCopy | K::EditCut => cx.send(FileOpsMsg::Clip {
                paths: marked(),
                cut: act == K::EditCut,
            }),
            K::EditPaste => {
                if let Some(dir) = self.base() {
                    cx.send(FileOpsMsg::Paste { dir });
                }
            }
            act => match PathForm::of_act(act) {
                Some(form) => {
                    let root = shelf.tree.root();
                    let lines: Vec<String> =
                        marked().iter().map(|path| form.of(path, root)).collect();
                    if !lines.is_empty() {
                        let said = Phrase::CopiedText(&lines.join(", ")).to_string();
                        cx.send(StatusMsg::Done(said));
                        cx.copy(lines.join("\n"));
                    }
                }
                None => self.walk(act, cx),
            },
        }
    }
}
