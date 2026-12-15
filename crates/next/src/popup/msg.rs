use std::path::PathBuf;

use crate::exec::{
    AskId, Asker,
    view::{AreaRef, Origin},
};

/// Вопрос с вариантами.
#[derive(Clone, Debug)]
pub struct Question {
    pub title: String,
    pub options: Vec<String>,
    /// Выбранный сначала вариант.
    pub primary: usize,
    /// Вариант Esc.
    pub cancel: usize,
}

impl PopupMsg {
    /// Меню у области `at` без места текста.
    pub fn menu(origin: Origin, at: AreaRef) -> Self {
        let anchor = None;

        PopupMsg::Menu { origin, at, anchor }
    }
}

#[derive(Debug)]
pub enum PopupMsg {
    Ask(Question, Asker<super::Popup>),
    /// Вопрос снят спросившим.
    Withdrawn(AskId),
    /// Открыть меню у области `at`: её действия в нём и выполняются.
    Menu {
        origin: Origin,
        at: AreaRef,
        /// Место текста, под которым стоит меню.
        anchor: Option<(PathBuf, (usize, usize))>,
    },
}
