use crate::exec::{SinglePublisher, ViewType};

/// Чего ждёт закрытие окна.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitPendingView {
    /// Записи файлов.
    Files,
    /// Конца команды git.
    Git,
}

/// Вид есть, пока закрытие окна чего-то ждёт.
pub struct ExitPending;

impl ViewType for ExitPending {
    type Publisher = SinglePublisher<super::UnsavedChanges>;
    type Id = ();
    type Value = ExitPendingView;
}
