//! Работа с файлами на диске: запись, перенос и копирование, отмена, создание, корзина.

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

use crate::infra::failure::Failure;

pub mod disk;
pub mod file_moves;
pub mod file_ops;
pub mod file_undo;
pub mod path_pattern;
pub mod untitled;

pub trait Trash {
    /// Убирает `path` в корзину.
    fn discard(&self, path: &Path) -> Result<(), Failure>;
    /// Метки для `restore` у только что убранных `paths`, по порядку; `None` - корзина её не даёт.
    /// Корзина ради них читается целиком, поэтому спрашивают о всех путях сразу.
    fn labels(&self, paths: &[PathBuf]) -> Vec<Option<OsString>>;
    /// Убирает `path` в корзину. Возвращает метку для `restore`, если корзина её даёт.
    fn trash(&self, path: &Path) -> Result<Option<OsString>, Failure> {
        self.discard(path)?;

        Ok(self.labels(&[path.to_owned()]).pop().flatten())
    }
    /// Возврат убранного: по метке ставит его на прежнее место. Корзина читается целиком и один раз,
    /// при первом возврате, поэтому на одну отмену берётся один такой возврат.
    fn restorer(&self) -> Restorer<'_>;
}

/// Возвращает из корзины убранное с меткой.
pub type Restorer<'a> = Box<dyn Fn(&OsStr) -> Result<(), RestoreError> + 'a>;

/// Почему корзина не вернула убранное.
#[derive(Clone, Debug, PartialEq)]
pub enum RestoreError {
    /// Записи с такой меткой в корзине нет.
    Missing,
    Failed(Failure),
}

#[derive(Debug)]
pub struct SystemTrash;

impl Trash for SystemTrash {
    fn discard(&self, path: &Path) -> Result<(), Failure> {
        crate::platform::trash(path)
    }

    fn labels(&self, paths: &[PathBuf]) -> Vec<Option<OsString>> {
        crate::platform::trash_labels(paths)
    }

    fn restorer(&self) -> Restorer<'_> {
        Box::new(crate::platform::restorer())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Один возврат читает корзину один раз и возвращает по меткам любое убранное до него.
    #[test]
    fn restorer_reads_the_trash_once() {
        let name = "files::tests::restorer_reads_the_trash_once";
        let data = crate::infra::util::TempDir::new("trash-data");
        let prefix = format!("XDG_DATA_HOME='{}'", data.display());
        if !crate::infra::util::is_rerun(&prefix, name) {
            return;
        }
        // Корзина в каталоге данных служит только его диску.
        let folder = PathBuf::from(std::env::var_os("XDG_DATA_HOME").unwrap()).join("files");
        std::fs::create_dir(&folder).unwrap();
        let paths = ["a", "b", "c"].map(|name| folder.join(name));
        let trashed = |path: &PathBuf| {
            std::fs::write(path, "x").unwrap();

            SystemTrash.trash(path).unwrap().expect("метка")
        };
        let labels = [trashed(&paths[0]), trashed(&paths[1])];
        let restore = SystemTrash.restorer();
        for (path, label) in paths.iter().zip(&labels) {
            restore(label).unwrap();
            assert!(path.exists());
        }
        // Убранного после чтения в списке нет, а новый возврат его находит.
        let label = trashed(&paths[2]);
        assert_eq!(restore(&label), Err(RestoreError::Missing));
        SystemTrash.restorer()(&label).unwrap();
        assert!(paths[2].exists());
    }

    /// Корзина тестов, в которых в неё ничего не должно попасть.
    pub struct NoTrash;

    impl Trash for NoTrash {
        fn discard(&self, path: &Path) -> Result<(), Failure> {
            panic!("в корзину: {}", path.display())
        }

        fn labels(&self, paths: &[PathBuf]) -> Vec<Option<OsString>> {
            panic!("метки: {paths:?}")
        }

        fn restorer(&self) -> Restorer<'_> {
            Box::new(|id| panic!("из корзины: {}", id.display()))
        }
    }
}
