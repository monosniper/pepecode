use std::path::PathBuf;

use crate::{
    exec::{AskId, Asker, Reply},
    popup::msg::Picked,
};

#[derive(Debug)]
pub enum GuardMsg {
    /// Закрыть окно.
    Quit,
    /// Закрыть тексты с правками.
    Close(Vec<PathBuf>),
    /// Ответ о правках при закрытии окна.
    QuitAnswered(Reply<Picked>),
    /// Ответ о правках при закрытии вкладок.
    CloseAnswered(Reply<Picked>),
    /// Сменить проект: можно ли - ответ, когда правок нет, они записаны или брошены.
    Leave(Asker<super::Guard>),
    /// Ответ о правках при смене проекта.
    LeaveAnswered(Reply<Picked>),
    Withdrawn(AskId),
}

/// Вопрос о смене проекта.
#[derive(Debug)]
pub struct Leave;
