//! Сообщения `History`: места ухода.

use std::path::PathBuf;

use pepe_core::Cursor;

use crate::app::ask::{Message, Ticket};

/// Сообщение истории переходов.
#[derive(Debug)]
pub(crate) enum HistoryMsg {
    /// С места ушли: оно встаёт в "назад", путь "вперёд" забыт; то же место подряд не
    /// повторяется.
    Left(PathBuf, Cursor),
    /// Шаг назад (`backward`) или вперёд по истории от показанного места.
    Step { backward: bool },
    /// Путь `old` переехал в `new`: места под ним ведут по новому (старый путь до
    /// `Fact::Moved`, Т6б).
    Moved(PathBuf, PathBuf),
    /// Ответ по билету: вопросов он не задаёт, ответ отбрасывается.
    #[expect(dead_code, reason = "вопросов не задаёт")]
    Answered(Ticket, crate::app::Answer),
}

impl Message for HistoryMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(HistoryMsg::Answered(ticket, answer))
    }
}
