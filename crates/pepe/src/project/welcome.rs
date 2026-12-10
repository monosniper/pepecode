//! Стартовый экран и пустой редактор проекта: выбор строки клавишами и нажатием.

use winit::keyboard::{Key, NamedKey};

use crate::app::App;
use crate::paint;

impl App {
    /// На месте редактора стартовый экран: нет ни проекта, ни открытых файлов.
    pub(crate) fn is_welcome(&self) -> bool {
        !self.files.has_project() && self.tabs.is_empty()
    }

    /// Клавиша на стартовом экране: стрелки двигают выбор по видимым строкам, Enter открывает
    /// выбранное, Delete убирает выбранный проект из недавних (`repeat` - удержание, не убирает).
    pub(crate) fn welcome_key(&mut self, key: &Key, repeat: bool) {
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
                crate::editor::keys::pick(key, self.session.picked, shape, true, |_| false) =>
            {
                self.session.picked = picked
            }
            Key::Named(NamedKey::Enter) => return self.accept(),
            Key::Named(NamedKey::Delete) if !repeat => return self.forget_picked(),
            _ => return,
        }
        self.redraw();
    }

    /// Нажатие на стартовом экране открывает строку под указателем, крестик строки убирает
    /// проект из недавних.
    pub(crate) fn welcome_click(&mut self) {
        let row = match self.mouse.hovered_target() {
            paint::Target::Welcome(paint::WelcomeSpot::Open) => 0,
            paint::Target::Welcome(paint::WelcomeSpot::Recent(index)) => index + 1,
            paint::Target::Welcome(paint::WelcomeSpot::Forget(index)) => {
                if let Some((root, _)) = self.session.recent.get(index) {
                    self.forget_recent(&root.clone());
                }
                return;
            }
            _ => return,
        };
        if row <= self.session.recent.len() {
            self.session.picked = row;
            self.accept();
        }
    }

    /// Убирает из недавних проект выбранной строки стартового экрана.
    pub(crate) fn forget_picked(&mut self) {
        let picked = self.session.picked.checked_sub(1);
        if let Some((root, _)) = picked.and_then(|index| self.session.recent.get(index)) {
            self.forget_recent(&root.clone());
        }
    }

    /// Нажатие на пункт пустого редактора `item`: то же, что его сочетание.
    pub(crate) fn empty_click(&mut self, item: paint::EmptyItem) {
        match item {
            paint::EmptyItem::File => self.ask(crate::search::prompt::PromptKind::File),
            paint::EmptyItem::Grep => self.ask(crate::search::prompt::PromptKind::Grep),
        }
    }

    /// Открывает выбранную строку стартового экрана: первая - диалог выбора папки,
    /// остальные - недавние проекты.
    pub(crate) fn accept(&mut self) {
        match self.session.picked.checked_sub(1) {
            Some(index) => self.switch_project(self.session.recent[index].0.clone()),
            None => self.choose(),
        }
    }
}
