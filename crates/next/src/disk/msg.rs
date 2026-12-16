use std::path::PathBuf;

use pepe_core::{Buffer, Snapshot};

use crate::{
    exec::work::Answer,
    world::{DiskStamp, Watched},
};

#[derive(Debug)]
pub enum DiskMsg {
    /// От слежки.
    Seen(Watched),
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
    /// Итог записи `revision` текстом уже получен.
    Ended { path: PathBuf, revision: u64 },
    /// Прочитано с диска, чтобы взять вместо текста `revision`.
    Taken {
        path: PathBuf,
        revision: u64,
        answer: Answer<Check>,
    },
}

/// Что на диске против текста и его последней записи.
#[derive(Debug)]
pub enum Check {
    /// Отметка та же, что знает текст.
    Same(Option<DiskStamp>),
    /// Файла нет.
    Gone,
    /// Не узнать, есть ли файл.
    Unknown,
    /// Содержимое - состояние `state` текста `revision`: нынешнего или последнего записанного.
    Ours {
        revision: u64,
        state: u64,
        stamp: DiskStamp,
    },
    /// Чужое.
    Other { buffer: Buffer, stamp: DiskStamp },
    /// Не читается; `error` - почему, если об этом ещё не сказано.
    Unread {
        stamp: DiskStamp,
        error: Option<String>,
    },
}

#[derive(Debug)]
pub enum Written {
    Done(DiskStamp),
    /// Файл изменился на диске: не записан.
    Refused,
    Failed(String),
}

#[derive(Debug)]
pub enum DiskEvent {
    /// Файлы сменились не нами; `moved` - из них те, что появились, пропали или переименованы;
    /// `all` - какие, неизвестно.
    Changed {
        paths: Vec<PathBuf>,
        moved: Vec<PathBuf>,
        all: bool,
    },
    /// Запись файла кончилась; `failure` - отказ словами.
    Written {
        path: PathBuf,
        failure: Option<String>,
    },
}
