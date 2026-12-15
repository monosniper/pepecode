use std::path::PathBuf;

use pepe_core::Buffer;

use crate::{exec::work::Answer, world::DiskStamp};

pub type Loaded = Result<(Buffer, Option<DiskStamp>), String>;

#[derive(Debug)]
pub enum TextsMsg {
    Open(PathBuf),
    Loaded(PathBuf, Answer<Loaded>),
    /// Прочитанный текст открыт: отметка его файла уже у `Disk`.
    Insert(Buffer),
    Close(PathBuf),
    /// Файл сменился вне редактора: текст с диска.
    Reload(Buffer),
    Save(Vec<PathBuf>),
    /// Состояние текста записано.
    Saved {
        path: PathBuf,
        state: u64,
    },
}

#[derive(Debug)]
pub enum TextsEvent {
    /// Указатель сдвинулся над местом текста; `None` - ушёл с текста.
    Pointed(Option<(PathBuf, (usize, usize))>),
}
