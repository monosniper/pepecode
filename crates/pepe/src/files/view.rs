//! Чтение `Files` для старого пути, кадра и тестов: дерево, показанный в нём путь, проект.

use std::path::Path;
#[cfg(test)]
use std::{collections::HashSet, path::PathBuf};

use pepe_core::Tree;

use super::Files;
use pepe_lib::session::places::entry;

impl Files {
    pub(crate) fn tree(&self) -> &Tree {
        &self.tree
    }

    /// Путь, показанный в дереве по просьбе: его строка видна выбранной без фокуса панели.
    pub(crate) fn found(&self) -> Option<&Path> {
        self.found.as_deref()
    }

    /// Ждущие раскрытия каталоги и путь, к которому прокрутится дерево.
    #[cfg(test)]
    pub(crate) fn pending(&self) -> (&HashSet<PathBuf>, Option<&Path>) {
        (&self.unfold, self.seek.as_deref())
    }

    /// Часть сеанса: раскрытые каталоги дерева.
    pub(crate) fn session_part(&self) -> Vec<u8> {
        let dirs = (self.tree.nodes().iter()).filter(|node| node.dir && node.open);
        let dirs = (dirs.map(|node| node.path.as_path())).chain(self.tree.open_inside_collapsed());

        dirs.flat_map(|dir| entry("dir", dir)).collect()
    }

    pub(crate) fn has_project(&self) -> bool {
        !self.tree().root().as_os_str().is_empty()
    }

    /// Заголовок окна: имя каталога проекта.
    pub(crate) fn title(&self) -> String {
        match self.tree().root().file_name() {
            Some(name) => format!("{} - PepeCode", name.to_string_lossy()),
            None => "PepeCode".into(),
        }
    }
}
