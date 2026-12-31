//! Состояния файлов проекта, по которым окрашиваются имена: какое у пути своё, какое от директории,
//! которую git назвал целиком, и есть ли изменения внутри директории.

use std::{
    borrow::Borrow,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use pepe_ui::git_status::{GitStatus, PathStatuses};

use super::path::RepoPath;

/// Путь в списке одного репозитория. Директории над ним ищутся по части его байтов, без нового пути
/// на каждую.
#[derive(Debug, PartialEq, Eq, Hash)]
struct ListedPath(RepoPath);

impl Borrow<[u8]> for ListedPath {
    fn borrow(&self) -> &[u8] {
        self.0.bytes()
    }
}

/// Директории над `path`, от ближней к корню репозитория.
fn folders_above(path: &[u8]) -> impl Iterator<Item = &[u8]> {
    let slashes = path.iter().enumerate().rev();

    (slashes.filter(|(_, byte)| **byte == b'/')).map(|(index, _)| &path[..index])
}

/// Состояния файлов одного репозитория.
#[derive(Debug, PartialEq)]
struct RepositoryStatuses {
    root: PathBuf,
    paths: HashMap<ListedPath, GitStatus>,
    /// Директории, внутри которых есть изменения.
    changed_folders: HashSet<ListedPath>,
}

/// Состояния файлов репозитория и его подмодулей. Путь с диска сводится к пути от корня своего
/// репозитория, только когда о нём спрашивают.
#[derive(Debug, Default, PartialEq)]
pub struct GitStatuses(Vec<RepositoryStatuses>);

impl GitStatuses {
    /// Добавляет состояния `entries` репозитория с корнем `root`: проекта или подмодуля.
    pub fn with_repository<'a>(
        mut self,
        root: &Path,
        entries: impl IntoIterator<Item = (&'a RepoPath, GitStatus)>,
    ) -> Self {
        let mut repository = RepositoryStatuses {
            root: root.to_owned(),
            paths: HashMap::new(),
            changed_folders: HashSet::new(),
        };
        for (path, status) in entries {
            repository.paths.insert(ListedPath(path.clone()), status);
            if status == GitStatus::Ignored {
                continue;
            }
            let mut folder = path.parent();
            // Над отмеченной директорией отмечены уже все.
            while let Some(path) =
                folder.filter(|path| !repository.changed_folders.contains(path.bytes()))
            {
                folder = path.parent();
                repository.changed_folders.insert(ListedPath(path));
            }
        }
        self.0.push(repository);

        self
    }

    /// Репозиторий, которому принадлежит `path`, и путь в нём; из вложенных - самый глубокий. Корень
    /// подмодуля принадлежит репозиторию над ним.
    fn place_of(&self, path: &Path) -> Option<(&RepositoryStatuses, RepoPath)> {
        let places = self.0.iter().filter_map(|repository| {
            let place = RepoPath::of(&repository.root, path)?;

            Some((repository, place))
        });

        places.min_by_key(|(_, place)| place.bytes().len())
    }
}

impl PathStatuses for GitStatuses {
    fn of(&self, path: &Path) -> Option<GitStatus> {
        let (repository, path) = self.place_of(path)?;
        if let Some(status) = repository.paths.get(path.bytes()) {
            return Some(*status);
        }
        // Новую и игнорируемую директории git называет целиком.
        let mut statuses =
            folders_above(path.bytes()).filter_map(|folder| repository.paths.get(folder));

        statuses
            .find(|status| matches!(status, GitStatus::Untracked | GitStatus::Ignored))
            .copied()
    }

    fn changed_inside(&self, folder: &Path) -> bool {
        self.place_of(folder)
            .is_some_and(|(repository, folder)| repository.changed_folders.contains(folder.bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(statuses: GitStatuses, root: &str, entries: &[(&str, GitStatus)]) -> GitStatuses {
        let entries: Vec<(RepoPath, GitStatus)> = entries
            .iter()
            .map(|&(path, status)| (path.into(), status))
            .collect();
        let entries = entries.iter().map(|(path, status)| (path, *status));

        statuses.with_repository(Path::new(root), entries)
    }

    #[test]
    fn files_inside_a_whole_untracked_folder_take_its_status_and_folders_above_are_changed() {
        let statuses = with(
            GitStatuses::default(),
            "/p",
            &[
                ("src/a.rs", GitStatus::Modified),
                ("new", GitStatus::Untracked),
                ("vendor", GitStatus::Ignored),
                ("lib/deep/c.rs", GitStatus::Added),
            ],
        );
        let of = |path: &str| statuses.of(Path::new(path));
        let changed_inside = |path: &str| statuses.changed_inside(Path::new(path));
        assert_eq!(of("/p/src/a.rs"), Some(GitStatus::Modified));
        assert_eq!(of("/p/new/deep/b.rs"), Some(GitStatus::Untracked));
        assert_eq!(of("/p/vendor/x/y.php"), Some(GitStatus::Ignored));
        assert_eq!(of("/p/src/b.rs"), None);
        assert_eq!(of("/other/src/a.rs"), None);
        for folder in ["/p/src", "/p/lib", "/p/lib/deep"] {
            assert!(changed_inside(folder), "{folder}");
        }
        assert!(!changed_inside("/p"));
        assert!(!changed_inside("/p/vendor"));
    }

    #[test]
    fn states_inside_a_submodule_are_its_own() {
        let statuses = with(
            GitStatuses::default(),
            "/p",
            &[
                ("libs", GitStatus::Ignored),
                ("libs/s", GitStatus::Modified),
            ],
        );
        let statuses = with(
            statuses,
            "/p/libs/s",
            &[
                ("src/a.rs", GitStatus::Modified),
                ("new", GitStatus::Untracked),
            ],
        );
        let of = |path: &str| statuses.of(Path::new(path));
        assert_eq!(of("/p/libs/s/src/b.rs"), None);
        assert_eq!(of("/p/libs/s/src/a.rs"), Some(GitStatus::Modified));
        assert_eq!(of("/p/libs/s/new/x"), Some(GitStatus::Untracked));
        assert_eq!(of("/p/libs/s"), Some(GitStatus::Modified));
        assert_eq!(of("/p/libs/x"), Some(GitStatus::Ignored));
        let changed_inside = |path: &str| statuses.changed_inside(Path::new(path));
        assert!(changed_inside("/p/libs/s/src"));
        assert!(!changed_inside("/p/libs/s"));
        assert!(changed_inside("/p/libs"));
    }
}
