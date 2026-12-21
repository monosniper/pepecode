//! Файлы: запись, перенос и копирование, шаги отмены, создание, имена.

use std::{
    ffi::{OsStr, OsString},
    path::Path,
};

pub mod disk;
pub mod file_moves;
pub mod file_ops;
pub mod file_undo;

/// Корзина.
pub trait Trash {
    /// Убирает `path`; метка - для `back`, если корзина её даёт.
    fn trash(&self, path: &Path) -> Result<Option<OsString>, String>;
    /// Возвращает убранное с меткой `id` на прежнее место.
    fn restore(&self, id: &OsStr) -> Result<(), String>;
}

/// Корзина системы.
#[derive(Debug)]
pub struct SystemTrash;

impl Trash for SystemTrash {
    fn trash(&self, path: &Path) -> Result<Option<OsString>, String> {
        crate::platform::trash(path)
    }

    fn restore(&self, id: &OsStr) -> Result<(), String> {
        crate::platform::restore(id)
    }
}
