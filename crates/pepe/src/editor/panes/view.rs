//! Чтение `Panes` кадром.

use super::Panes;

impl Panes {
    /// Число рядов вкладок на экране своей панели и другой, по раскладке последнего кадра.
    pub(crate) fn rows(&self) -> (usize, usize) {
        self.rows
    }
}
