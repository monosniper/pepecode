use std::path::PathBuf;

use crate::exec::Reply;

#[derive(Debug)]
pub enum GuardMsg {
    /// Закрыть окно.
    Quit,
    /// Закрыть тексты с правками.
    Close(Vec<PathBuf>),
    QuitAnswered(Reply<usize>),
    CloseAnswered(Vec<PathBuf>, Reply<usize>),
}
