use std::path::PathBuf;

use super::view::ServerReply;
use crate::{config::view::Language, exec::work::Answer};

#[derive(Debug)]
pub enum ServersMsg {
    Signal(Language, ServerSignal),
    Outlined {
        path: PathBuf,
        answer: Answer<ServerReply>,
    },
}

/// Что прислал процесс сервера сам.
#[derive(Debug)]
pub enum ServerSignal {
    /// Замечания к тексту `revision`: строка и текст.
    Problems {
        path: PathBuf,
        revision: u64,
        lines: Vec<(usize, String)>,
    },
    /// Процесс кончился.
    Lost,
}
