use std::path::PathBuf;

use crate::{
    exec::{QuestionId, Reply, Responder},
    popup::msg::PopupAnswer,
};

#[derive(Debug)]
pub enum UnsavedChangesMsg {
    /// Закрыть окно.
    Quit,
    /// Закрыть тексты с правками.
    Close(Vec<PathBuf>),
    /// Ответ о правках при закрытии окна.
    QuitAnswered(Reply<PopupAnswer>),
    /// Ответ о правках при закрытии вкладок.
    CloseAnswered(Reply<PopupAnswer>),
    /// Сменить проект: можно ли - ответ, когда правок нет, они записаны или брошены.
    SwitchProject(Responder<super::UnsavedChanges>),
    /// Ответ о правках при смене проекта.
    SwitchAnswered(Reply<PopupAnswer>),
    Withdrawn(QuestionId),
}

/// Вопрос о смене проекта.
#[derive(Debug)]
pub struct CanSwitchProject;
