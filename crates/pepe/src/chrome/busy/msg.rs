//! Сообщения `Busy`: фоновая работа заказчиков, её подписи в строке статуса.

use crate::app::ask::{By, Message, Ticket};
use crate::text::{Text, t};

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

impl BackgroundWork {
    /// Короткая подпись работы в строке статуса.
    pub(crate) fn label(self) -> &'static str {
        match self {
            BackgroundWork::Opening => t(Text::WorkOpening),
            BackgroundWork::Listing => t(Text::WorkListing),
            BackgroundWork::Saving => t(Text::WorkSaving),
            BackgroundWork::Choosing => t(Text::WorkChoosing),
            BackgroundWork::Searching => t(Text::WorkSearching),
            BackgroundWork::Replacing => t(Text::WorkReplacing),
            BackgroundWork::SavingSettings => t(Text::WorkSavingSettings),
            BackgroundWork::Chatting => "Claude",
            BackgroundWork::Branching => t(Text::WorkBranching),
            BackgroundWork::Viewing => t(Text::WorkViewing),
            BackgroundWork::Switching => t(Text::WorkSwitching),
            BackgroundWork::Connecting => t(Text::WorkConnecting),
            BackgroundWork::Defining => t(Text::WorkDefining),
            BackgroundWork::Providing => t(Text::WorkProviding),
            BackgroundWork::Indexing => t(Text::WorkIndexing),
            BackgroundWork::Referencing => t(Text::WorkReferencing),
            BackgroundWork::ReadingVideoFrame => t(Text::WorkReadingVideoFrame),
            BackgroundWork::Moving => t(Text::WorkMoving),
            BackgroundWork::Copying => t(Text::WorkCopying),
            BackgroundWork::CheckingEnvironment => t(Text::WorkCheckingEnvironment),
            BackgroundWork::Installing => t(Text::WorkInstalling),
        }
    }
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
