//! Сообщения `Guard`: запись файлов по одной, вопросы о несохранённых правках.

use std::path::PathBuf;

use crate::app::ask::{Message, Ticket};

/// Какие файлы писать: `None` - все с несохранёнными правками.
pub(crate) type Scope = Option<Vec<PathBuf>>;

/// Сообщение стражу записи и закрытия.
#[derive(Debug)]
pub(crate) enum GuardMsg {
    /// Записать файлы с правками из списка (`None` - все): идёт запись - после неё.
    Save(Scope),
    /// Запись кончилась; `failure` - отказ (по первому файлу, остальные сосчитаны).
    Written { failure: Option<String> },
    /// Закрыть окно: идёт запись - после неё, правки - вопрос, иначе выход.
    Close,
    /// Закрыть тексты `paths` с несохранёнными правками: спросить, записать ли.
    Unsaved { paths: Vec<PathBuf> },
    /// Ответ на вопрос.
    Answered(Ticket, crate::app::Answer),
}

impl Message for GuardMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(GuardMsg::Answered(ticket, answer))
    }
}
