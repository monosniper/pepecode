use std::path::PathBuf;

use crate::{
    exec::{QuestionId, Reply, Responder},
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
    Leave(Responder<super::Guard>),
    /// Ответ о правках при смене проекта.
    LeaveAnswered(Reply<Picked>),
    Withdrawn(QuestionId),
}

/// Вопрос о смене проекта.
#[derive(Debug)]
pub struct Leave;
