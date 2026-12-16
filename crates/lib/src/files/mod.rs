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
pub trait Bin {
    /// Убирает `path`; метка - для `back`, если корзина её даёт.
    fn put(&self, path: &Path) -> Result<Option<OsString>, String>;
    /// Возвращает убранное с меткой `id` на прежнее место.
    fn back(&self, id: &OsStr) -> Result<(), String>;
}

/// Корзина системы.
#[derive(Debug)]
pub struct SystemBin;

impl Bin for SystemBin {
    fn put(&self, path: &Path) -> Result<Option<OsString>, String> {
        crate::platform::trash(path)
    }

    fn back(&self, id: &OsStr) -> Result<(), String> {
        crate::platform::restore(id)
    }
}
