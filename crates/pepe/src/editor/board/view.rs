//! Чтение `Board` для окна, кадра и тестов.

use super::Board;
use crate::infra::clipboard::Link;

impl Board {
    /// Ждёт чтения буфера: копия и вставка сейчас получат отказ.
    pub(crate) fn busy(&self) -> bool {
        self.asked.is_some()
    }

    /// Доступ окна к потоку буфера: дисплей при открытии окна, остановка при выходе.
    pub(crate) fn link(&self) -> Link {
        self.clipboard.link()
    }

    /// Записанное в буфер.
    #[cfg(test)]
    pub(crate) fn text(&self) -> Option<&str> {
        self.clipboard.text()
    }
}
