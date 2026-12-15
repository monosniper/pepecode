use std::path::PathBuf;

use crate::exec::Reply;

#[derive(Debug)]
pub enum GuardMsg {
    /// Закрыть окно.
    Quit,
    /// Закрыть показанную вкладку.
    CloseShown,
    QuitAnswered(Reply<usize>),
    CloseAnswered(PathBuf, Reply<usize>),
}
