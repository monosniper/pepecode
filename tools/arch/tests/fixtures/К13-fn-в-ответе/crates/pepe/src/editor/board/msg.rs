//! Сообщения Board.

use crate::app::ask::Asker;

#[derive(Debug)]
pub(crate) enum BoardMsg {
    Copy { text: String, asker: Asker<Board> },
}

#[derive(Debug)]
pub(crate) enum BoardAnswer {
    Copied,
    Pasted { text: Option<String>, line: bool },
    Refused,
    Hook(fn(u8)),
}
