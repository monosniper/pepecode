//! Чтение `Disk` для старого пути сверки с диском (Т5).

use std::path::Path;

use crate::files::disk::Disk;

impl Disk {
    /// Стенограмму `path` ведёт идущий чат: она с диском не сверяется.
    pub(crate) fn live(&self, path: &Path) -> bool {
        self.live.contains(path)
    }
}
