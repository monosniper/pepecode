//! Маршрутизация к всплывающим спискам: свёртка дополнения.

use crate::{app::App, chrome::popup::menu::Menu};

impl App {
    /// Список дополнения без вариантов закрывается; ждущий ответ сервера ещё может его открыть.
    pub(crate) fn fold_completion(&mut self) {
        if self.parts.popup.menu().is_some_and(Menu::completing) {
            self.within(|parts| &mut parts.popup, |popup, fx| popup.close(false, fx));
        }
    }
}
