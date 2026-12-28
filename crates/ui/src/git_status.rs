//! Состояния файлов в git, по которым окрашиваются имена. Состояние пути - своё или директории, которую
//! git назвал целиком. Для директории известно и то, есть ли изменения внутри.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

/// Состояние файла в git.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitStatus {
    Modified,
    /// Добавлен в индекс.
    Added,
    Untracked,
    Deleted,
    Renamed,
    Conflict,
    Ignored,
}

/// В каком состоянии подмодуль показан в дереве.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmoduleState {
    /// Стоит на записанном коммите.
    Recorded,
    /// Стоит на другом коммите.
    Shifted,
    /// Не скачан: его директория пуста.
    Missing,
}

/// Состояния путей проекта и директории, внутри которых есть изменения.
#[derive(Debug, Default, PartialEq)]
pub struct GitStatuses {
    paths: HashMap<PathBuf, GitStatus>,
    changed_dirs: HashSet<PathBuf>,
    /// Корни подмодулей: состояния их файлов дал другой репозиторий.
    submodule_roots: HashSet<PathBuf>,
}

impl GitStatuses {
    /// Собирает состояния `entries`. Директории, внутри которых есть изменения, помечаются вплоть до
    /// корня проекта `root`, но не он сам. Изменения внутри подмодулей (`submodule_roots`) дальше их
    /// корней не видны.
    pub fn new(
        root: &Path,
        entries: impl IntoIterator<Item = (PathBuf, GitStatus)>,
        submodule_roots: HashSet<PathBuf>,
    ) -> Self {
        let paths: HashMap<PathBuf, GitStatus> = entries.into_iter().collect();
        let changed_paths = (paths.iter()).filter(|(_, status)| **status != GitStatus::Ignored);
        let dirs_above = |path: &PathBuf| {
            let dirs = path.ancestors().skip(1);

            let is_border = |dir: &Path| dir == root || submodule_roots.contains(dir);

            dirs.take_while(|dir| !is_border(dir) && dir.starts_with(root))
                .map(Path::to_owned)
                .collect::<Vec<_>>()
        };
        let changed_dirs = changed_paths
            .flat_map(|(path, _)| dirs_above(path))
            .collect();

        Self {
            paths,
            changed_dirs,
            submodule_roots,
        }
    }

    /// Состояние пути `path`: своё, а если его нет, но путь лежит в неотслеживаемой или
    /// игнорируемой директории своего репозитория, - её состояние.
    pub fn of(&self, path: &Path) -> Option<GitStatus> {
        if let Some(status) = self.paths.get(path) {
            return Some(*status);
        }
        let dir_status = |dir| match self.paths.get(dir) {
            Some(GitStatus::Untracked) => Some(GitStatus::Untracked),
            Some(GitStatus::Ignored) => Some(GitStatus::Ignored),
            _ => None,
        };

        let dirs = path.ancestors().skip(1);

        dirs.take_while(|dir| !self.submodule_roots.contains(*dir))
            .find_map(dir_status)
    }

    /// Есть ли внутри директории `dir` изменённые, добавленные или неотслеживаемые файлы.
    pub fn changed_inside(&self, dir: &Path) -> bool {
        self.changed_dirs.contains(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_inside_a_whole_untracked_folder_take_its_status_and_folders_above_are_changed() {
        let root = Path::new("/p");
        let statuses = GitStatuses::new(
            root,
            [
                (PathBuf::from("/p/src/a.rs"), GitStatus::Modified),
                (PathBuf::from("/p/new"), GitStatus::Untracked),
                (PathBuf::from("/p/vendor"), GitStatus::Ignored),
                (PathBuf::from("/p/lib/deep/c.rs"), GitStatus::Added),
            ],
            HashSet::new(),
        );
        assert_eq!(
            statuses.of(Path::new("/p/src/a.rs")),
            Some(GitStatus::Modified)
        );
        assert_eq!(
            statuses.of(Path::new("/p/new/deep/b.rs")),
            Some(GitStatus::Untracked)
        );
        assert_eq!(
            statuses.of(Path::new("/p/vendor/x/y.php")),
            Some(GitStatus::Ignored)
        );
        assert_eq!(statuses.of(Path::new("/p/src/b.rs")), None);
        assert!(statuses.changed_inside(Path::new("/p/src")));
        assert!(statuses.changed_inside(Path::new("/p/lib")));
        assert!(statuses.changed_inside(Path::new("/p/lib/deep")));
        assert!(!statuses.changed_inside(Path::new("/p")));
        assert!(!statuses.changed_inside(Path::new("/p/vendor")));
    }
    #[test]
    fn states_inside_a_submodule_are_its_own() {
        let root = Path::new("/p");
        let statuses = GitStatuses::new(
            root,
            [
                (PathBuf::from("/p/libs"), GitStatus::Ignored),
                (PathBuf::from("/p/libs/s"), GitStatus::Modified),
                (PathBuf::from("/p/libs/s/src/a.rs"), GitStatus::Modified),
                (PathBuf::from("/p/libs/s/new"), GitStatus::Untracked),
            ],
            HashSet::from([PathBuf::from("/p/libs/s")]),
        );
        let of = |path: &str| statuses.of(Path::new(path));
        assert_eq!(of("/p/libs/s/src/b.rs"), None);
        assert_eq!(of("/p/libs/s/new/x"), Some(GitStatus::Untracked));
        assert_eq!(of("/p/libs/s"), Some(GitStatus::Modified));
        assert_eq!(of("/p/libs/x"), Some(GitStatus::Ignored));
        assert!(statuses.changed_inside(Path::new("/p/libs/s/src")));
        assert!(!statuses.changed_inside(Path::new("/p/libs/s")));
        assert!(statuses.changed_inside(Path::new("/p/libs")));
    }
}
