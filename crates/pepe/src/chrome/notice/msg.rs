//! Сообщения `Notice`: что показать в строке статуса.

use crate::app::ask::{Message, Ticket};

/// Сообщение строке статуса.
#[derive(Debug)]
pub(crate) enum NoticeMsg {
    /// Обычное сообщение.
    Show(String),
    /// Ошибка: красным со значком.
    Fail(String),
    /// Сделано: с галочкой.
    Done(String),
    /// Сообщение гаснет: начато действие.
    Clear,
}

impl Message for NoticeMsg {
    fn answered(_: Ticket, _: crate::app::Answer) -> Option<Self> {
        None
    }
}
