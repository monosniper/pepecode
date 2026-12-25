use std::path::PathBuf;

use pepe_core::diff::TextEdits;
use pepe_lib::format::FormatError;

use crate::{
    disk::msg::Overwrite,
    exec::{Reply, work::Answer},
    servers::msg::ServerResponse,
};

#[derive(Debug)]
pub enum FormattingMsg {
    /// Отформатировать показанный текст или выделенное в нём.
    Format,
    /// Текст записывают, а его язык форматируется при сохранении: отформатировать и записать.
    BeforeSave { path: PathBuf, overwrite: Overwrite },
    /// Правки готовы, или форматирование не удалось.
    Finished {
        path: PathBuf,
        serial: u64,
        answer: Answer<Result<TextEdits, FormatError>>,
    },
    ServerAnswered {
        path: PathBuf,
        serial: u64,
        reply: Reply<ServerResponse>,
    },
}
