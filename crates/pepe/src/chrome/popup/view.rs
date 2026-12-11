//! Чтение всплывающего списка для кадра, ввода и тестов.

use super::Popup;
use crate::chrome::menu::Menu;

impl Popup {
    pub(crate) fn menu(&self) -> Option<&Menu> {
        self.menu.as_ref()
    }

    /// Скрытые виды мест в списке мест.
    pub(crate) fn usages_hidden(&self) -> u8 {
        self.usages_hidden
    }
}
