use std::path::PathBuf;

/// Что сказать в строке статуса; сказанное гаснет на следующем действии пользователя и переходе к
/// месту.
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
