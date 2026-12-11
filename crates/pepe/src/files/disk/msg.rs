//! Сообщения `Disk`: отметки диска открытых файлов.

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use crate::app::ask::{Message, Ticket};

/// Время правки и размер файла на диске: по ним видно, что файл изменился вне редактора.
pub(crate) type Stamp = (Option<SystemTime>, u64);

/// Отметка файла `path` на диске; `None` - файла нет или он не читается.
pub(crate) fn stamp(path: &Path) -> Option<Stamp> {
    let file = fs::metadata(path).ok()?;

    Some((file.modified().ok(), file.len()))
}

/// Сообщение открытым файлам против диска.
#[derive(Debug)]
pub(crate) enum DiskMsg {
    /// Отметка диска файла `path`, снятая до его чтения; `None` - файла нет.
    Stamp { path: PathBuf, stamp: Option<Stamp> },
}

impl Message for DiskMsg {
    fn answered(_: Ticket, _: crate::app::Answer) -> Option<Self> {
        None
    }
}
