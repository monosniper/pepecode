use std::path::PathBuf;

use crate::{exec::Reply, servers::msg::Told};

#[derive(Debug)]
pub enum CompletionMsg {
    /// Ответ о вариантах у курсора текста `path`.
    Answered(PathBuf, Reply<Told>),
}
