//! Сообщения `Servers`: ответ `Need`, можно ли запускать сервер языка.

use crate::app::ask::{Message, Ticket};

/// Сообщение языковым серверам.
#[derive(Debug)]
pub(crate) enum ServersMsg {
    /// Ответ `Need` о сервере языка.
    Answered(Ticket, crate::app::Answer),
}

impl Message for ServersMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(ServersMsg::Answered(ticket, answer))
    }
}
