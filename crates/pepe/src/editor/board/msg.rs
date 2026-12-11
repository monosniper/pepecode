//! Сообщения `Board` и его ответ спрашивающему.

use super::Board;
use crate::app::ask::{Asker, Message, Ticket};

/// Сообщение буферу обмена.
#[derive(Debug)]
pub(crate) enum BoardMsg {
    /// Текст `text` - в буфер; `lines` - строки курсоров без выделения: такой же текст
    /// вставится целыми строками. Ответ всегда: `Copied` или `Refused`; "скопировано" и
    /// "буфер занят" пишет спрашивающий, вырезает он же после `Copied`.
    Copy {
        text: String,
        lines: bool,
        asker: Asker<Board>,
    },
    /// Текст буфера: ответ `Pasted` или `Refused`.
    Paste { asker: Asker<Board> },
    /// Поток чтения ответил: текст, `None` - вставлять нечего, либо ошибка (поток упал - тоже).
    Got(Result<Option<String>, String>),
}

/// Ответ буфера обмена: записано; прочитано (`line` - текст скопирован строками курсоров);
/// отказ - буфер занят чтением или недоступен.
#[derive(Debug)]
pub(crate) enum BoardAnswer {
    Copied,
    Pasted { text: Option<String>, line: bool },
    Refused,
}

impl Message for BoardMsg {
    fn answered(_: Ticket, _: crate::app::Answer) -> Option<Self> {
        None
    }
}
