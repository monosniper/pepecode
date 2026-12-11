//! Сообщения `Setup` (экран настроек и вкладка "Клавиши"): клавиши, щелчки и открытие экрана
//! идут старым путём (Т15в, Т20б); вход - ответы `Board` и `Prompt`, отчёт своего потока.

use crate::app::ask::{Message, Ticket};

/// Сообщение экрану настроек.
#[derive(Debug)]
pub(crate) enum SetupMsg {
    /// Ответ `Board` (копия из поля поиска вкладки "Клавиши", вставка в него) или `Prompt`
    /// (поле узла GitLab).
    Answered(Ticket, crate::app::Answer),
    /// Отчёт своего потока о подключениях: строки; поток упал - пустой.
    Connections(Vec<String>),
}

impl Message for SetupMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(SetupMsg::Answered(ticket, answer))
    }
}
