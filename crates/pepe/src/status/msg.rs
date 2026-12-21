use std::path::PathBuf;

/// Что сказать в строке статуса; сказанное исчезает на следующей команде тексту и просьбе его
/// записать.
#[derive(Debug)]
pub enum StatusMsg {
    Show(String),
    /// Отказ или ошибка.
    Fail(String),
    /// Сделано.
    Done(String),
    /// Файл журнала: его открывает сообщение о внутренней ошибке.
    Journal(PathBuf),
}
