use std::path::PathBuf;

use pepe_core::{Buffer, Snapshot};

use crate::{exec::work::Answer, world::DiskStamp};

#[derive(Debug)]
pub enum DiskMsg {
    /// Отметка файла, снятая до его чтения.
    Stamped {
        path: PathBuf,
        stamp: Option<DiskStamp>,
    },
    /// Слежка: пути сменились.
    Seen(Vec<PathBuf>),
    Checked(PathBuf, Answer<Check>),
    Write {
        snapshot: Snapshot,
        state: u64,
    },
    Written {
        path: PathBuf,
        state: u64,
        answer: Answer<Written>,
    },
    /// Текст с диска вместо своего.
    Taken(PathBuf, Answer<Result<(Buffer, Option<DiskStamp>), String>>),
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
    /// Запись файла кончилась.
    Written { failed: bool },
}
