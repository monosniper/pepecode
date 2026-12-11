//! Сообщения `Chrome`: экран настроек и нехватка идут старым путём (Т15в, Т7б), окошки - у
//! `Popup`; вход - только ответ `Board` о поле поиска вкладки "Клавиши".

use crate::app::ask::{Message, Ticket};

/// Сообщение остатку обвязки окна.
#[derive(Debug)]
pub(crate) enum ChromeMsg {
    /// Ответ `Board`: копия из поля поиска вкладки "Клавиши" или вставка в него.
    Answered(Ticket, crate::app::Answer),
}

impl Message for ChromeMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(ChromeMsg::Answered(ticket, answer))
    }
}
