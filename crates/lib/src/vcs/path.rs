//! Путь файла от корня репозитория, каким его знает git: байты через `/`, не обязательно UTF-8.

use std::{
    fmt,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use pepe_core::{ShownName, shown_name};

use crate::platform;

/// Путь файла или директории от корня репозитория. Равенство и порядок - по байтам, как у git: имена,
/// которые выглядят одинаково, - разные файлы. Строкой он не становится: для человека его пишет
/// `shown`, для git - `GitArgs` и `ObjectRef`, на диске его находит `on_disk`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RepoPath(Arc<[u8]>);

impl RepoPath {
    /// Путь из вывода git; у директории git ставит в конце косую черту. `None` - это не путь внутри
    /// репозитория: он пуст, полный или выходит за корень.
    pub(in crate::vcs) fn from_git(bytes: &[u8]) -> Option<Self> {
        let bytes = bytes.strip_suffix(b"/").unwrap_or(bytes);
        let mut parts = bytes.split(|&byte| byte == b'/');
        let is_inside = !bytes.contains(&0)
            && parts.all(|part| !part.is_empty() && part != b"." && part != b"..");

        is_inside.then(|| RepoPath(bytes.into()))
    }

    /// Путь файла `path` с диска в репозитории с корнем `root`; `None` - файл не внутри него. Пути с
    /// диска и пути git сравнивают только так: переводится тот, что с диска.
    pub fn of(root: &Path, path: &Path) -> Option<Self> {
        let path = path.strip_prefix(root).ok()?;
        let mut bytes = Vec::with_capacity(path.as_os_str().len());
        for component in path.components() {
            let Component::Normal(name) = component else {
                return None;
            };
            if !bytes.is_empty() {
                bytes.push(b'/');
            }
            bytes.extend_from_slice(platform::bytes(name));
        }

        (!bytes.is_empty()).then(|| RepoPath(bytes.into()))
    }

    /// Файл в рабочей копии `root`; `None` - системе такое имя не записать.
    pub fn on_disk(&self, root: &Path) -> Option<PathBuf> {
        Some(root.join(platform::os_str(&self.0)?))
    }

    pub(in crate::vcs) fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// Путь строкой для тех, кто ещё передаёт его git словом: байты не из UTF-8 в ней заменены.
    pub fn lossy_text(&self) -> String {
        String::from_utf8_lossy(&self.0).into_owned()
    }

    /// Путь для показа.
    pub fn shown(&self) -> ShownName<'_> {
        shown_name(&self.0)
    }

    /// Директория и имя файла для показа; у файла в корне директория пустая.
    pub fn shown_parts(&self) -> (ShownName<'_>, ShownName<'_>) {
        let (folder, name) = self.split();

        (shown_name(folder), shown_name(name))
    }

    /// Имя файла без директории.
    pub fn file_name(&self) -> &[u8] {
        self.split().1
    }

    /// Директория файла; `None` - он в корне.
    pub fn parent(&self) -> Option<RepoPath> {
        let (folder, _) = self.split();

        (!folder.is_empty()).then(|| RepoPath(folder.into()))
    }

    fn split(&self) -> (&[u8], &[u8]) {
        match self.0.iter().rposition(|&byte| byte == b'/') {
            Some(slash) => (&self.0[..slash], &self.0[slash + 1..]),
            None => (&[], &self.0),
        }
    }

    /// Это сама директория `folder` или путь внутри неё.
    pub fn starts_with(&self, folder: &RepoPath) -> bool {
        (self.0.strip_prefix(&*folder.0))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(b"/"))
    }
}

impl fmt::Debug for RepoPath {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "RepoPath({})", self.shown())
    }
}

/// Путь для тестов и замеров, записанный обычной строкой.
#[cfg(any(test, feature = "tests", feature = "measure"))]
impl From<&str> for RepoPath {
    fn from(path: &str) -> Self {
        RepoPath::from_git(path.as_bytes()).expect("путь внутри репозитория")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcs::test_repository::ODD_NAMES;

    #[test]
    fn path_goes_to_the_disk_and_back() {
        let root = Path::new("/r/с пробелом");
        for name in ODD_NAMES {
            let path = RepoPath::from_git(name).unwrap();
            let file = path.on_disk(root).unwrap();
            assert!(platform::bytes(file.as_os_str()).ends_with(name));
            assert_eq!(RepoPath::of(root, &file), Some(path.clone()), "{path:?}");
            assert_eq!(path.bytes(), *name);
        }
    }

    #[test]
    fn only_paths_inside_the_repository_are_taken() {
        for bytes in [
            &b""[..],
            b"/",
            b"/etc/passwd",
            b"..",
            b"../x",
            b"a/../../x",
            b"./a",
            b"a//b",
            b"a\0b",
        ] {
            assert_eq!(RepoPath::from_git(bytes), None, "{bytes:?}");
        }
        assert_eq!(RepoPath::from_git(b"a/b/"), RepoPath::from_git(b"a/b"));
        assert!(RepoPath::from_git(b"..a/.b").is_some());
        let of = |path: &str| RepoPath::of(Path::new("/r"), Path::new(path));
        assert_eq!(of("/r"), None, "сам корень");
        assert_eq!(of("/other/a"), None);
        assert_eq!(of("/r/../x"), None);
        assert_eq!(of("/r/a//b/"), Some("a/b".into()));
    }

    #[test]
    fn folders_are_told_by_whole_names() {
        let path = |path: &str| RepoPath::from(path);
        assert!(path("a/b").starts_with(&path("a")));
        assert!(path("a").starts_with(&path("a")));
        assert!(!path("ab").starts_with(&path("a")));
        assert!(!path("a").starts_with(&path("a/b")));
        assert_eq!(path("a/b/c").parent(), Some(path("a/b")));
        assert_eq!(path("a").parent(), None);
        assert_eq!(path("a/b").file_name(), b"b");
        assert_eq!(path("a").shown_parts().0.text, "");
    }

    /// Порядок - как в индексе git, а не по буквам.
    #[test]
    fn order_is_by_bytes() {
        let mut paths = ["я", "a.b", "B", "a/b", "a"].map(RepoPath::from);
        paths.sort();
        assert_eq!(paths, ["B", "a", "a.b", "a/b", "я"].map(RepoPath::from));
    }
}
