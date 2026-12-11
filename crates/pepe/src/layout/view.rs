//! Чтение `Layout` кадром, маршрутизатором старого пути и тестами.

use super::{Layout, msg::Split};

/// Ширина панели файлов при запуске и после двойного нажатия на её границе.
pub(crate) const PANEL_WIDTH: f32 = 272.0;

impl Layout {
    /// Хранимая раскладка.
    pub(crate) fn split(&self) -> Split {
        self.split
    }

    /// Ширина, которую спрятанная панель файлов вернёт при показе.
    #[cfg(test)]
    pub(crate) fn restore(&self) -> f32 {
        self.restore
    }
}
