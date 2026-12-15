use std::path::PathBuf;

use pepe_core::Buffer;

use crate::{exec::work::Answer, world::DiskStamp};

pub type Loaded = Result<(Buffer, Option<DiskStamp>), String>;

/// Как показать открытый файл.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct How {
    /// В правой панели.
    pub aside: bool,
    /// Показать вкладку.
    pub show: bool,
}

#[derive(Debug)]
pub enum TextsMsg {
    /// Открыть файл; читаемому - показать его иначе.
    Open { path: PathBuf, how: How },
    Loaded {
        path: PathBuf,
        answer: Answer<Loaded>,
    },
    /// Закрыть тексты; о правленых спрашивает `Guard`.
    Close { paths: Vec<PathBuf> },
    /// Закрыть вместе с правками.
    Drop { paths: Vec<PathBuf> },
    /// Текст с диска вместо текста `revision`; с `force` - и вместо правок, сделанных после неё.
    Reload {
        path: PathBuf,
        revision: u64,
        buffer: Buffer,
        stamp: Option<DiskStamp>,
        force: bool,
    },
    /// Записать; с `over` - и поверх чужих перемен на диске.
    Save { paths: Vec<PathBuf>, over: bool },
    /// Состояние `state` текста `revision` записано, отметка файла - `stamp`.
    Saved {
        path: PathBuf,
        revision: u64,
        state: u64,
        stamp: Option<DiskStamp>,
    },
    /// Курсор - на место (строка, символ).
    Go { path: PathBuf, at: (usize, usize) },
}

#[derive(Debug)]
pub enum TextsEvent {
    /// Указатель сдвинулся над местом текста; `None` - ушёл с текста.
    Pointed(Option<(PathBuf, (usize, usize))>),
}
