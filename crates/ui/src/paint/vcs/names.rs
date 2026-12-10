//! Цвет имени файла или папки по пути - один на вкладки, дерево, поиск файла и поиск по
//! проекту: состояние в git, папка с изменениями внутри, чужой проекту файл.

use std::path::Path;

use crate::git_status::GitStatus;
use crate::paint::{Painter, blend};

impl Painter {
    /// Цвет имени `path` (папки, если `dir`) поверх цвета `base` места. Состояние git, кроме
    /// игнорируемого, - своим цветом темы; чужой проекту файл - смещён к тёплому цвету
    /// чужих; игнорируемый - приглушён; папка с изменениями внутри - цветом изменённого.
    pub(in crate::paint) fn name_color(&self, path: &Path, dir: bool, base: u32) -> u32 {
        let theme = &self.theme;
        let (root, statuses, folders) = (&self.names.0, &self.names.1, self.names.2);
        match statuses.of(path) {
            Some(GitStatus::Modified | GitStatus::Renamed) => theme.modified,
            Some(GitStatus::Added) => theme.added,
            Some(GitStatus::Untracked) => theme.untracked,
            Some(GitStatus::Deleted) => theme.deleted,
            Some(GitStatus::Conflict) => theme.conflict,
            _ if pepe_core::is_outside_project(path, root) => blend(base, theme.foreign, 170),
            Some(GitStatus::Ignored) => theme.dim,
            None if dir && folders && statuses.changed_inside(path) => theme.modified,
            None => base,
        }
    }
}
