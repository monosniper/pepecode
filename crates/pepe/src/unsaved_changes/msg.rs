use std::path::PathBuf;

use crate::{
    exec::{AfterExit, QuestionId, Reply, Responder},
    popup::msg::PopupAnswer,
};

#[derive(Debug)]
pub enum UnsavedChangesMsg {
    /// Закрыть окно и сделать названное.
    Quit(AfterExit),
    /// Закрыть тексты с правками.
    Close(Vec<PathBuf>),
    /// Текст, который ждёт записи, сейчас отформатируют: это не правка пользователя, и вкладка всё
    /// равно закроется.
    Reformatting(PathBuf),
    /// Пользователь ответил о правках при закрытии окна.
    QuitAnswered(AfterExit, Reply<PopupAnswer>),
    /// Пользователь ответил о правках при закрытии вкладок.
    CloseAnswered(Reply<PopupAnswer>),
    /// Спросить, можно ли сменить проект. Ответ приходит, когда правок нет, они записаны или
    /// брошены.
    SwitchProject(Responder<super::UnsavedChanges>),
    /// Пользователь ответил о правках при смене проекта.
    SwitchAnswered(Reply<PopupAnswer>),
    Withdrawn(QuestionId),
}

/// Вопрос, можно ли сменить проект.
#[derive(Debug)]
pub struct CanSwitchProject;
