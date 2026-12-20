//! Цвет имени файла или папки по пути - один на вкладки, дерево, поиск файла и поиск по
//! проекту: состояние в git, папка с изменениями внутри, чужой проекту файл.

use std::path::Path;

use crate::draw::base::{Painter, blend};
use crate::git_status::{GitStatus, GitStatuses};
use crate::theme::Theme;

/// Корень проекта, состояния его файлов и красить ли папки с изменениями внутри.
pub type Names<'a> = (&'a Path, &'a GitStatuses, bool);

/// Цвет имени `path` (папки, если `dir`) поверх цвета `base` места; `root` - корень проекта,
/// `folders` - красить ли папки с изменениями внутри. Состояние git, кроме игнорируемого, -
/// своим цветом темы; чужой проекту файл - смещён к тёплому цвету чужих; игнорируемый -
/// приглушён; папка с изменениями внутри - цветом изменённого.
pub fn name_color(
    theme: &Theme,
    (root, statuses, folders): Names,
    (path, dir): (&Path, bool),
    base: u32,
) -> u32 {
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

impl Painter {
    /// Цвет имени `path` (папки, если `dir`) поверх цвета `base` места: `name_color` по
    /// корню, состояниям и подсветке папок окна.
    pub(in crate::draw::base) fn name_color(&self, path: &Path, dir: bool, base: u32) -> u32 {
        let names = (&*self.names.0, &*self.names.1, self.names.2);

        name_color(&self.theme, names, (path, dir), base)
    }
}
