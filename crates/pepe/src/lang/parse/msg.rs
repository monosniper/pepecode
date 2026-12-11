//! Сообщения `Parse`: ответы о тексте файла с номером, цвета кусков кода файлов.

use std::{path::PathBuf, sync::Arc};

use crate::app::ask::{Message, Ticket};
use crate::lang::{
    parse::semantic_tokens::Token,
    syntax::{Colors, ParseResult},
};

/// Сообщение `Parse`: ответы о тексте файла с номером, цвета кусков кода файлов.
#[derive(Debug)]
pub(crate) enum ParseMsg {
    /// Цвета от своего потока подсветки либо текст ошибки.
    Highlighted(PathBuf, u64, Result<ParseResult, String>),
    /// Семантические токены от `Servers`.
    Tokens(PathBuf, u64, Vec<Token>),
    /// Поставлены грамматики: подсветка заново.
    Restart,
    /// Кускам кода файлов `files` вне файла (строки поиска по проекту, списка мест) нужны
    /// цвета разбора всего файла; `from_tabs` - куски взяты из открытых текстов, а не с диска.
    Color {
        files: Vec<PathBuf>,
        from_tabs: bool,
    },
    /// Свой поток цветов: цвета строк файла на диске.
    FileColored(PathBuf, Arc<Colors>),
}

impl Message for ParseMsg {
    fn answered(_: Ticket, _: crate::app::Answer) -> Option<Self> {
        None
    }
}
