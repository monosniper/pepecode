//! Сообщения `Guard`: вопросы о несохранённых правках.

use std::path::PathBuf;

use crate::app::ask::{Message, Ticket};

/// Сообщение стражу записи и закрытия.
#[derive(Debug)]
pub(crate) enum GuardMsg {
    /// Закрыть тексты `paths` с несохранёнными правками (`exit` - закрыть окно): спросить,
    /// записать ли.
    Unsaved { paths: Vec<PathBuf>, exit: bool },
    /// Ответ на вопрос.
    Answered(Ticket, crate::app::Answer),
}

impl Message for GuardMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(GuardMsg::Answered(ticket, answer))
    }
}
