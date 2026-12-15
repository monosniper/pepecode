use std::path::PathBuf;

use crate::exec::Reply;

#[derive(Debug)]
pub enum GuardMsg {
    /// Закрыть окно.
    Quit,
    /// Закрыть тексты с правками.
    Close(Vec<PathBuf>),
    /// Ответ о правках файлов при закрытии окна.
    QuitAnswered(Vec<PathBuf>, Reply<usize>),
    /// Ответ о правках файлов при закрытии вкладок.
    CloseAnswered(Vec<PathBuf>, Reply<usize>),
}
