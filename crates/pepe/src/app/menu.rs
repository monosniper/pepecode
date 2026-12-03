//! Меню по правой кнопке мыши в редакторе.

use pepe_core::Command;
use winit::keyboard::{Key, NamedKey};

use super::{App, Follow, pane, scale};

/// Строки меню: подпись и сочетание клавиш того же действия.
pub(super) const ITEMS: [(&str, &str); 6] = [
    ("Перейти к определению", "Ctrl+B"),
    ("Найти использования", "Alt+F7"),
    ("Авторы строк", "Ctrl+Alt+A"),
    ("Вырезать", "Ctrl+X"),
    ("Копировать", "Ctrl+C"),
    ("Вставить", "Ctrl+V"),
];

impl App {
    /// Правая кнопка в редакторе: меню у указателя. Без выделения курсор встаёт под указатель,
    /// чтобы действия меню относились к этому месту.
    pub(super) fn open_menu(&mut self) {
        let Some(editor) = self
            .tabs
            .get(self.active)
            .filter(|editor| editor.buffer().is_supported())
        else {
            return;
        };
        if let (None, Some(cursor)) = (editor.selection(), self.pointed(self.pointer.y)) {
            self.act(
                Command::Place {
                    cursor,
                    select: false,
                },
                Follow::Stay,
            );
        }
        self.focus(false);
        self.menu = Some((self.pointer.x, self.pointer.y, 0));
        self.redraw();
    }

    /// Клавиша при открытом меню: стрелки выбирают строку, Enter выполняет, остальные закрывают.
    pub(super) fn menu_key(&mut self, key: &Key) {
        let Some((x, y, picked)) = self.menu.take() else {
            return;
        };
        match key {
            Key::Named(NamedKey::ArrowDown) => self.menu = Some((x, y, (picked + 1) % ITEMS.len())),
            Key::Named(NamedKey::ArrowUp) => {
                self.menu = Some((x, y, picked.checked_sub(1).unwrap_or(ITEMS.len() - 1)));
            }
            Key::Named(NamedKey::Enter) => self.choose_item(picked),
            _ => {}
        }
        self.redraw();
    }

    /// Нажатие левой кнопки при открытом меню: строка под указателем выполняется, меню закрывается.
    pub(super) fn menu_click(&mut self) {
        let (Some((x, y, _)), Some(surface)) = (self.menu.take(), &self.surface) else {
            return;
        };
        let window = surface.window();
        let (area, scale) = (pane(window, self.split), scale(window, self.split));
        let at = (self.pointer.x, self.pointer.y);
        let row = self.painter.popup_row(at, (x, y), scale, &ITEMS, area);
        self.redraw();
        if let Some(row) = row {
            self.choose_item(row);
        }
    }

    fn choose_item(&mut self, item: usize) {
        match item {
            0 => self.define("textDocument/definition"),
            1 => self.define("textDocument/references"),
            2 => self.toggle_blame(),
            3 => self.exchange('x'),
            4 => self.exchange('c'),
            _ => self.exchange('v'),
        }
    }
}
