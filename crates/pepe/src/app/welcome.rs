//! Стартовый экран и пустой редактор проекта: выбор строки клавишами и нажатием.

use winit::keyboard::{Key, NamedKey};

use super::App;
use crate::paint;

impl App {
    /// На месте редактора стартовый экран: нет ни проекта, ни открытых файлов.
    pub(super) fn is_welcome(&self) -> bool {
        !self.has_project() && self.tabs.is_empty()
    }

    /// Клавиша на стартовом экране: стрелки двигают выбор по видимым строкам, Enter открывает
    /// выбранное.
    pub(super) fn greet(&mut self, key: &Key) {
        let Some((area, scale)) = self.pane_frame() else {
            return;
        };
        let fit = paint::welcome_fit(area.height, scale);
        // Окно могли уменьшить: выбор остаётся на видимой строке.
        let last = self.session.recent.len().min(fit);
        self.session.picked = self.session.picked.min(last);
        let shape = (last + 1, last + 1);
        match key {
            _ if let Some(picked) =
                super::keys::pick(key, self.session.picked, shape, true, |_| false) =>
            {
                self.session.picked = picked
            }
            Key::Named(NamedKey::Enter) => return self.accept(),
            _ => return,
        }
        self.redraw();
    }

    /// Нажатие на стартовом экране открывает строку под указателем.
    pub(super) fn greet_click(&mut self) {
        let row = match self.mouse.hot {
            paint::Target::Welcome(paint::WelcomeSpot::Open) => 0,
            paint::Target::Welcome(paint::WelcomeSpot::Recent(index)) => index + 1,
            _ => return,
        };
        if row <= self.session.recent.len() {
            self.session.picked = row;
            self.accept();
        }
    }

    /// Нажатие на пункт пустого редактора `item`: то же, что его сочетание.
    pub(super) fn empty_click(&mut self, item: paint::EmptyItem) {
        match item {
            paint::EmptyItem::File => self.ask(super::Ask::File),
            paint::EmptyItem::Grep => self.ask(super::Ask::Grep),
        }
    }

    /// Открывает выбранную строку стартового экрана: первая - диалог выбора папки,
    /// остальные - недавние проекты.
    pub(super) fn accept(&mut self) {
        match self.session.picked.checked_sub(1) {
            Some(index) => self.switch_project(self.session.recent[index].0.clone()),
            None => self.choose(),
        }
    }
}
