//! Сообщения Prompt.

use std::path::PathBuf;

use pepe_core::Cursor;

use crate::app::ask::{Asker, Ticket};

#[derive(Debug)]
pub(crate) enum PromptMsg {
    Ask { asker: Asker<Prompt> },
    Offer { to: Ticket, seq: u64, hits: Vec<Hit> },
    Close(Ticket),
}

#[derive(Debug)]
pub(crate) enum PromptAnswer {
    Typed { text: String, picked: Option<Hit>, back: bool, entered: Entered },
    Typing { text: String, with: Option<String>, seq: u64 },
    Dismissed,
}

impl std::fmt::Debug for Hit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

pub(crate) struct Hit {
    pub(crate) label: String,
    pub(crate) aim: RowTarget,
    pub(crate) letters: Vec<usize>,
}

#[derive(Debug)]
pub(crate) enum RowTarget {
    File { path: PathBuf, place: Option<Cursor> },
    Branch { name: String, remote: bool },
    Title,
}

#[derive(Debug)]
pub(crate) enum Entered {
    Field,
    All,
    Replace,
}
