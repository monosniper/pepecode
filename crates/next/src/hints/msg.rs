use std::path::PathBuf;

use crate::{
    exec::{Reply, work::Answer},
    world::ServerReply,
};

/// Слово текста, о котором спросили.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub path: PathBuf,
    pub revision: u64,
    /// Версия видимого, при котором спросили.
    pub viewport: Option<u64>,
    pub line: usize,
    /// Первый символ слова.
    pub column: usize,
}

#[derive(Debug)]
pub enum HintsMsg {
    Answered(Word, Reply<Answer<ServerReply>>),
}
