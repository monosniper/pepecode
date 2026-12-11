//! Сообщения `Panes`: закрытие вкладок.

use std::path::PathBuf;

use crate::app::ask::{Message, Ticket};

/// Сообщение раскладке вкладок и панелей.
#[derive(Debug)]
pub(crate) enum PanesMsg {
    /// Закрыть вкладки: какие - решает `Panes`, тексты закрывает `Texts`.
    Close(Closing),
}

/// Какие вкладки закрыть.
#[derive(Debug)]
pub(crate) enum Closing {
    /// Показанную с клавишами.
    Active,
    /// Вкладку файла.
    Tab(PathBuf),
    /// Все вкладки панели с клавишами.
    Pane,
    /// Пункт меню вкладки `path`: вкладки её панели.
    Menu { path: PathBuf, action: CloseAction },
}

/// Какие вкладки панели закрывает пункт меню вкладки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum CloseAction {
    This,
    Others,
    Right,
    All,
}

impl CloseAction {
    /// Закрывает ли пункт меню вкладки `index` вкладку `other`.
    pub(crate) fn closes(self, index: usize, other: usize) -> bool {
        match self {
            Self::This => other == index,
            Self::Others => other != index,
            Self::Right => other > index,
            Self::All => true,
        }
    }
}

impl Message for PanesMsg {
    fn answered(_: Ticket, _: crate::app::Answer) -> Option<Self> {
        None
    }
}
