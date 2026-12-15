use crate::exec::{AskId, Asker, view::Origin};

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

#[derive(Debug)]
pub enum PopupMsg {
    Ask(Question, Asker<super::Popup>),
    /// Вопрос снят спросившим.
    Withdrawn(AskId),
    /// Открыть меню.
    Menu(Origin),
}
