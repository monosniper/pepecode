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
}

impl Message for HistoryMsg {
    fn answered(_: Ticket, _: crate::app::Answer) -> Option<Self> {
        None
    }
}
