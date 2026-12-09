//! Системы, кроме Linux: зависимое от системы не поддерживается, каждая функция отвечает
//! ошибкой.

use std::{
    ffi::{OsStr, OsString},
    fs::OpenOptions,
    io,
    path::{Path, PathBuf},
    process::{Child, Command},
    time::Duration,
};

use super::Change;
use crate::infra::proxy::Proxy;

const UNSUPPORTED: &str = "не поддерживается на этой системе: pepe работает только под Linux";

fn unsupported() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, UNSUPPORTED)
}

pub const PHPANTOM: Option<(&str, &str)> = None;

/// Диалог выбора папки.
#[derive(Clone, Default)]
pub struct Chooser;

impl Chooser {
    pub fn ask(&self) -> Result<Option<PathBuf>, String> {
        Err(UNSUPPORTED.into())
    }

    pub fn close(&self) {}
}

/// Слежка за каталогами.
pub struct Watcher;

impl Watcher {
    pub fn start(_: Proxy<Result<(Vec<Change>, bool), String>>) -> io::Result<Self> {
        Err(unsupported())
    }

    pub fn watch(&mut self, _: &Path) {}

    pub fn moved(&mut self, _: &Path, _: &Path) {}

    pub fn unwatch(&mut self, _: &Path) {}

    pub fn clear(&mut self) {}
}

pub fn home() -> Option<PathBuf> {
    None
}

pub fn state() -> Option<PathBuf> {
    None
}

pub fn cache() -> Option<PathBuf> {
    None
}

pub fn config() -> Option<PathBuf> {
    None
}

pub fn data_home() -> Option<PathBuf> {
    None
}

pub fn data() -> Option<PathBuf> {
    None
}

pub fn open(_: &OsStr) -> Result<(), String> {
    Err(UNSUPPORTED.into())
}

pub fn trash(_: &Path) -> Result<Option<String>, String> {
    Err(UNSUPPORTED.into())
}

pub fn restore(_: &str) -> Result<(), String> {
    Err(UNSUPPORTED.into())
}

/// Приоритет не понижается: команда как есть.
pub fn low_priority(command: &[impl AsRef<OsStr>]) -> Vec<OsString> {
    command
        .iter()
        .map(|word| word.as_ref().to_owned())
        .collect()
}

pub fn own_group(command: &mut Command) -> &mut Command {
    command
}

pub fn kill_group(_: u32) -> io::Result<Child> {
    Err(unsupported())
}

pub fn uuid() -> Result<String, String> {
    Err(UNSUPPORTED.into())
}

pub fn sha256(_: &Path, _: Duration) -> Result<String, String> {
    Err(UNSUPPORTED.into())
}

#[cfg(test)]
pub fn mode(_: &Path) -> io::Result<u32> {
    Err(unsupported())
}

#[cfg(test)]
pub fn set_mode(_: &Path, _: u32) -> io::Result<()> {
    Err(unsupported())
}

pub fn owner_only(options: &mut OpenOptions) -> &mut OpenOptions {
    options
}

pub fn symlink(_: impl AsRef<Path>, _: impl AsRef<Path>) -> io::Result<()> {
    Err(unsupported())
}

/// Байты пути в кодировке стандартной библиотеки.
pub fn bytes(path: &OsStr) -> &[u8] {
    path.as_encoded_bytes()
}

/// Путь из байтов UTF-8; другие байты дают пустой путь.
pub fn os_str(bytes: &[u8]) -> &OsStr {
    OsStr::new(std::str::from_utf8(bytes).unwrap_or_default())
}

pub fn os_string(bytes: Vec<u8>) -> OsString {
    String::from_utf8_lossy(&bytes).into_owned().into()
}
