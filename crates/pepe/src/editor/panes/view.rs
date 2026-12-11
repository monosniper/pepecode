//! Чтение `Panes` кадром.

use std::{ops::Index, path::Path};

use super::Panes;

impl Index<usize> for Panes {
    type Output = Path;

    fn index(&self, index: usize) -> &Path {
        &self.tabs[index]
    }
}

impl Panes {
    /// Число рядов вкладок на экране своей панели и другой, по раскладке последнего кадра.
    pub(crate) fn rows(&self) -> (usize, usize) {
        self.rows
    }
}
