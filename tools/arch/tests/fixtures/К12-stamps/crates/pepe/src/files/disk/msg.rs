//! Сообщения Disk.

use std::path::PathBuf;

#[derive(Debug)]
pub(crate) struct DiskEventBatch {
    pub(crate) tabs: Vec<PathBuf>,
    pub(crate) foreign: Vec<PathBuf>,
    pub(crate) moved: Vec<PathBuf>,
    pub(crate) scope: bool,
    pub(crate) stamps: Vec<u64>,
}

#[derive(Debug)]
pub(crate) enum DiskAnswer {
    SettingsWritten(Result<String, String>),
}
