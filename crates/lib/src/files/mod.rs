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
    /// Возвращает убранное с меткой `id` на прежнее место.
    fn restore(&self, id: &OsStr) -> Result<(), RestoreError>;
}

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

    fn restore(&self, id: &OsStr) -> Result<(), RestoreError> {
        crate::platform::restore(id)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Корзина тестов, в которых в неё ничего не должно попасть.
    pub struct NoTrash;

    impl Trash for NoTrash {
        fn discard(&self, path: &Path) -> Result<(), Failure> {
            panic!("в корзину: {}", path.display())
        }

        fn labels(&self, paths: &[PathBuf]) -> Vec<Option<OsString>> {
            panic!("метки: {paths:?}")
        }

        fn restore(&self, id: &OsStr) -> Result<(), RestoreError> {
            panic!("из корзины: {}", id.display())
        }
    }
}
