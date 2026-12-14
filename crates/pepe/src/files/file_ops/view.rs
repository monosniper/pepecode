//! Чтение `FileOps` кадром: поле имени в строке дерева и вырезанное.

use std::path::PathBuf;

use crate::files::file_ops::FileOps;

/// Что дерево рисует от `FileOps`: каталог или путь поля имени, папка ли новое, ошибка под
/// полем, вырезанные пути.
#[derive(Debug, Default)]
pub(crate) struct TreeView {
    pub(crate) target: PathBuf,
    pub(crate) folder: bool,
    pub(crate) error: Option<String>,
    pub(crate) cut: Vec<PathBuf>,
}

impl FileOps {
    pub(crate) fn tree_view(&self) -> TreeView {
        let cut = match &self.clip {
            Some((paths, true)) => paths.clone(),
            _ => Vec::new(),
        };

        TreeView {
            target: self.target.clone(),
            folder: self.folder,
            error: self.error.clone(),
            cut,
        }
    }
}
