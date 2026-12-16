use std::path::PathBuf;

use crate::{exec::Reply, popup::msg::Picked};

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
}
