use std::path::PathBuf;

use crate::{exec::work::Answer, servers::view::ServerReply};

/// Слово текста, о котором спросили.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub path: PathBuf,
    pub revision: u64,
    pub line: usize,
    /// Первый символ слова.
    pub column: usize,
}

#[derive(Debug)]
pub enum HintsMsg {
    Answered(Word, Answer<ServerReply>),
}
