//! Сообщения `Parse`: ответы о тексте файла с номером.

use std::path::PathBuf;

use crate::app::ask::{Message, Ticket};
use crate::lang::{parse::semantic_tokens::Token, syntax::ParseResult};

/// Сообщение `Parse`: ответы о тексте файла с номером.
#[derive(Debug)]
pub(crate) enum ParseMsg {
    /// Цвета от своего потока подсветки либо текст ошибки.
    Highlighted(PathBuf, u64, Result<ParseResult, String>),
    /// Семантические токены от `Servers`.
    Tokens(PathBuf, u64, Vec<Token>),
    /// Поставлены грамматики: подсветка заново.
    Restart,
}

impl Message for ParseMsg {
    fn answered(_: Ticket, _: crate::app::Answer) -> Option<Self> {
        None
    }
}
