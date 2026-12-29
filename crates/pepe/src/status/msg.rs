use std::path::PathBuf;

use crate::exec::view::WorkId;

/// Что показать в строке статуса. Сообщение исчезает при следующей команде тексту или его записи.
#[derive(Debug)]
pub enum StatusMsg {
    Show(String),
    /// Убрать сообщение.
    Clear,
    /// Сообщение об ошибке или отказе.
    Fail(String),
    /// Сообщение, что действие удалось.
    Done(String),
    /// Запомнить файл журнала: его открывает нажатие на сообщение о внутренней ошибке.
    Journal(PathBuf),
}

#[derive(Debug)]
pub enum StatusEvent {
    /// Пользователь просит остановить работу; останавливает её компонент, который её ведёт.
    StopChosen(WorkId),
}
