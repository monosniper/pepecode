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

#[derive(Debug)]
pub(crate) enum Entered {
    Field,
    All,
    Replace,
}

#[derive(Debug)]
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
