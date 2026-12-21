use std::path::PathBuf;

use crate::{exec::Reply, servers::msg::ServerResponse};

#[derive(Debug)]
pub enum CompletionMsg {
    /// Ответ о вариантах у курсора текста `path`.
    Answered(PathBuf, Reply<ServerResponse>),
}
