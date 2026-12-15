//! Чтение экрана настроек: кадр (раздел, строка, сдвиги, вид вкладки "Клавиши"), мышь старого
//! пути (показан ли, тянут ли шапку) и тесты.

use super::Setup;
use crate::chrome::setup::settings_dialog::KEYS;
use crate::paint::KeysView;
use pepe_lib::config::settings::Settings;

impl Setup {
    /// Открыт экран настроек.
    pub(crate) fn setup_shown(&self) -> bool {
        self.dialog.shown.is_some()
    }

    /// Раздел и строка открытого экрана настроек.
    pub(crate) fn setup_place(&self) -> Option<(usize, usize)> {
        self.dialog.shown
    }

    /// Верх колонки раздела в пикселях.
    pub(crate) fn setup_top(&self) -> f64 {
        self.dialog.scroll.top()
    }

    /// Сдвиг экрана настроек от места посреди окна.
    pub(crate) fn setup_shift(&self) -> (f32, f32) {
        self.dialog.shift
    }

    /// Показана вкладка "Клавиши".
    pub(crate) fn keys_shown(&self) -> bool {
        self.dialog
            .shown
            .is_some_and(|(section, _)| section == KEYS)
    }

    /// Вкладка "Клавиши": запись, поиск, поверхность.
    #[cfg(test)]
    pub(crate) fn keys_tab(&self) -> &crate::chrome::setup::settings_dialog::keys::KeysTab {
        &self.dialog.keys
    }

    /// Экран настроек тянут за шапку.
    pub(crate) fn moving(&self) -> bool {
        self.moving.is_some()
    }

    /// Вид вкладки "Клавиши", если она показана; `now` - действующие настройки, зажатые
    /// модификаторы - по последнему `Fact::Modifiers`.
    pub(crate) fn keys_view(&self, now: &Settings) -> Option<KeysView> {
        let shown = self.keys_shown();

        shown.then(|| self.dialog.keys.view(Self::key_facts(now), self.mods))
    }
}
