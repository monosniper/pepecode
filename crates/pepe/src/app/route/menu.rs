//! Маршрутизация к всплывающим спискам: клавиши и щелчок, выбор в списках старого пути, пункты
//! меню действий, копирование путей.

use std::path::{Path, PathBuf};

use pepe_core::Command;
use pepe_ui::keys::{Act, Mods};

use crate::editor::texts::msg::{Aim, How, TextsMsg};
use crate::{
    app::{App, command},
    chrome::menu::{
        Kind, Menu,
        actions::{PathForm, TabAction},
        keys::{MenuKey, MenuStep},
    },
    editor::panes::msg::{Closing, PanesMsg},
    editor::texts::msg::ScrollAfter,
    keymap::msg::Press,
    paint,
    text::Phrase,
};

impl App {
    /// Клавиша при открытом списке: стрелки выбирают строку, Enter выполняет, остальные закрывают.
    pub(crate) fn menu_key(&mut self, press: &Press) -> bool {
        let pressed = MenuKey {
            act: press.act,
            stroke: press.stroke,
            text: press.text.as_deref(),
            repeat: press.repeat,
            held: press.held(Mods::CTRL) || press.held(Mods::ALT),
            shift: press.held(Mods::SHIFT),
        };
        let usage = command!(self.popup, |popup, fx| match popup.menu_key(pressed) {
            MenuStep::Redraw => {
                fx.redraw();
                None
            }
            MenuStep::ToggleUsage(bit) => Some(bit),
            MenuStep::Forget(row) => {
                popup.forget(row, fx);
                None
            }
            MenuStep::Choose(aside) => {
                popup.choose(None, aside, fx);
                None
            }
            MenuStep::Close => {
                popup.close(true, fx);
                None
            }
            MenuStep::Nothing => None,
        });
        if let Some(Some(bit)) = usage {
            self.toggle_usage(bit);
        }

        true
    }

    /// Нажатие левой кнопки при открытом списке: строка под указателем выполняется, список
    /// закрывается. `false` - нажатие мимо списка: оно достаётся тому, что под указателем.
    pub(crate) fn menu_click(&mut self) -> bool {
        if self.surface.is_none() {
            return false;
        }
        let spot = match self.parts.mouse.hovered_target() {
            paint::Target::Popup(spot) => Some(spot),
            _ => None,
        };
        let over = self.parts.mouse.zone() == paint::Zone::Float;
        let aside = self.parts.mouse.modifiers().shift_key();
        if let Some(paint::PopupSpot::Filter(bit)) = spot {
            self.toggle_usage(bit);

            return true;
        }
        let taken = command!(self.popup, |popup, fx| match spot {
            Some(paint::PopupSpot::Forget(row)) => {
                popup.forget(row, fx);
                true
            }
            Some(paint::PopupSpot::Row(row)) => {
                popup.choose(Some(row), aside, fx);
                true
            }
            Some(paint::PopupSpot::Name) => true,
            _ if over => true,
            _ => {
                popup.close(true, fx);
                false
            }
        });

        taken == Some(true)
    }

    /// Список дополнения без вариантов закрывается; ждущий ответ сервера ещё может его открыть.
    pub(crate) fn fold_completion(&mut self) {
        if self.parts.popup.menu().is_some_and(Menu::completing) {
            self.within(|parts| &mut parts.popup, |popup, fx| popup.close(false, fx));
        }
    }
}

impl App {
    /// Пути `paths` в виде `form` - в буфер обмена, по строке на путь.
    pub(crate) fn copy_paths(&mut self, paths: &[PathBuf], form: PathForm) {
        let (true, false) = (self.parts.board.ready(), paths.is_empty()) else {
            return;
        };
        let root = self.parts.files.tree().root();
        let lines: Vec<String> = paths.iter().map(|path| form.of(path, root)).collect();
        self.parts.board.copy(lines.join("\n"));
        self.done(Phrase::CopiedText(&lines.join(", ")).to_string());
    }

    /// Выполняет строку `row` списка старого пути (дополнение, места, кодировки, исправления), а
    /// без неё - выбранную клавишами; место из списка мест с `aside` открывается в соседней
    /// панели.
    pub(crate) fn choose_item(&mut self, menu: Menu, row: Option<usize>, aside: bool) {
        let Some(item) = menu.original(row.unwrap_or(menu.picked)) else {
            return;
        };
        self.redraw();
        match menu.kind {
            Kind::Completion(_) => self.insert_completion(menu, row),
            Kind::Places { mut places, .. } if item < places.len() => {
                let (path, place) = places.swap_remove(item);
                self.acted();
                let how = How::jump(self.records(), aside);
                let at = Some(Aim::center(place, true));
                self.send(TextsMsg::Open { path, at, how });
            }
            Kind::Encoding(path) => self.encodings_menu(path, item == 0),
            Kind::Encodings { path, reread, list } => match (list.get(item), reread) {
                (Some(&encoding), true) => self.reread_in(path, encoding),
                (Some(&encoding), false) => self.save_in(path, encoding),
                (None, _) => {}
            },
            Kind::Fixes(asking, mut list) if item < list.len() => {
                self.fix(asking, list.swap_remove(item));
            }
            Kind::Places { .. } | Kind::Fixes(..) | Kind::Acts { .. } | Kind::Asked(_) => {}
        }
    }

    /// Пункт меню вкладки `index`.
    pub(crate) fn tab_action(&mut self, index: usize, action: Option<TabAction>) {
        match action {
            Some(TabAction::Carry) => self.move_tab_to_other_pane(index, None),
            Some(TabAction::Path(form)) => {
                let path = (self.parts.texts.at(self.parts.panes.get(index)))
                    .map(|tab| tab.buffer().path().to_owned());
                self.copy_paths(path.as_slice(), form);
            }
            // Вкладки закрываются в панели той, что под меню.
            Some(action) => {
                let path = self.parts.panes.get(index).map(Path::to_owned);
                if let Some((path, action)) = path.zip(action.close()) {
                    self.send(PanesMsg::Close(Closing::Menu { path, action }));
                }
            }
            None => {}
        }
    }

    /// Пункт меню строки дерева.
    pub(crate) fn tree_action(&mut self, act: Act) {
        let form = match act {
            Act::ListOpenAside => return self.open_aside_picked(),
            Act::TreeNewFile => return self.ask_create(false),
            Act::TreeNewFolder => return self.ask_create(true),
            Act::TreeRename => return self.ask_rename(),
            Act::EditCut => return self.clip_files(true),
            Act::EditCopy => return self.clip_files(false),
            Act::EditPaste => return self.paste_files(),
            Act::TreeDelete => return self.trash(),
            Act::PathCopy => PathForm::Full,
            Act::PathCopyFromRoot => PathForm::FromRoot,
            Act::PathCopyName => PathForm::Name,
            _ => return,
        };
        let marked = self.parts.files.tree().marked();
        let paths: Vec<PathBuf> = marked.iter().map(|node| node.path.clone()).collect();
        self.copy_paths(&paths, form);
    }

    /// Пункт меню текста по правой кнопке.
    pub(crate) fn text_action(&mut self, act: Act) {
        let command = match act {
            Act::GitBlame => return self.git(crate::vcs::Git::ToggleBlame),
            Act::EditCut => return self.exchange('x'),
            Act::EditCopy => return self.exchange('c'),
            Act::EditPaste => return self.exchange('v'),
            Act::DocsRaw => return self.show_docs_raw(true),
            Act::DocsRendered => return self.show_docs_raw(false),
            Act::ViewWrap => return self.toggle_wrap(),
            Act::CaretSelectNext => Command::SelectNext,
            Act::CaretSelectEvery => Command::SelectEvery,
            Act::CaretSingle => Command::SingleCaret,
            _ => return,
        };
        self.edit_shown(command, ScrollAfter::Reveal);
    }
}
