use std::path::PathBuf;

use pepe_core::{Buffer, Snapshot};

use crate::{exec::work::Answer, world::DiskStamp};

#[derive(Debug)]
pub enum DiskMsg {
    /// Слежка: пути сменились.
    Seen(Vec<PathBuf>),
    /// Сверить открытый файл с диском.
    Check(PathBuf),
    /// Итог сверки текста `revision`.
    Checked {
        path: PathBuf,
        revision: u64,
        answer: Answer<Check>,
    },
    /// Записать; с `over` - и поверх чужих перемен.
    Write {
        snapshot: Snapshot,
        state: u64,
        over: bool,
    },
    Written {
        path: PathBuf,
        revision: u64,
        state: u64,
        answer: Answer<Written>,
    },
    /// Текст с диска вместо своего `revision`.
    Taken {
        path: PathBuf,
        revision: u64,
        answer: Answer<Result<(Buffer, Option<DiskStamp>), String>>,
    },
}

/// Итог сверки файла с известной отметкой.
#[derive(Debug)]
pub enum Check {
    Same,
    Gone,
    /// Изменён; текст прочитан, если во вкладке не было правок.
    Changed {
        stamp: DiskStamp,
        text: Option<Buffer>,
    },
    /// Изменён, но не читается.
    Unread(DiskStamp),
}

#[derive(Debug)]
pub enum Written {
    Done(Option<DiskStamp>),
    /// Файл изменился на диске: не записан.
    Refused,
    Failed(String),
}

#[derive(Debug)]
pub enum DiskEvent {
    /// Файлы сменились не нами; `all` - какие, неизвестно.
    Changed { paths: Vec<PathBuf>, all: bool },
    /// Запись файла кончилась.
    Written { failed: bool },
}
