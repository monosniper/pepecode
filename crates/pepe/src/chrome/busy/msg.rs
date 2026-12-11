//! Сообщения `Busy`: фоновая работа заказчиков, её подписи в строке статуса.

use crate::app::ask::{By, Message, Ticket};

/// Фоновая работа: пока она идёт, её подпись - в строке статуса.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum BackgroundWork {
    Opening,
    Listing,
    Saving,
    Choosing,
    Searching,
    Replacing,
    SavingSettings,
    Chatting,
    Branching,
    Viewing,
    Switching,
    Connecting,
    Defining,
    Providing,
    Indexing,
    Referencing,
    ReadingVideoFrame,
    Moving,
    Copying,
    CheckingEnvironment,
    Installing,
}

/// Сообщение о фоновой работе.
#[derive(Debug, PartialEq)]
pub(crate) enum BusyMsg {
    /// Началась работа заказчика `by`: её подпись стоит в строке статуса до его `End`.
    Begin { work: BackgroundWork, by: By },
    /// Работа заказчика `by` кончилась.
    End { work: BackgroundWork, by: By },
    /// Работа заказчика `by` идёт (`on`) или нет: индексация, ответ сервера.
    Set {
        work: BackgroundWork,
        on: bool,
        by: By,
    },
}

impl Message for BusyMsg {
    fn answered(_: Ticket, _: crate::app::Answer) -> Option<Self> {
        None
    }
}
