//! Сообщения Texts.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use pepe_core::{Cursor, Encoding, Snapshot};

use crate::app::ask::Ticket;
use crate::lang::language::Language;

#[derive(Debug)]
pub(crate) enum TextsMsg {
    Open { path: PathBuf },
    Drop(Vec<PathBuf>),
    Answered(Ticket, Answer),
}

#[derive(Debug)]
pub(crate) struct Doc {
    pub(crate) path: PathBuf,
    pub(crate) revision: u64,
    pub(crate) snapshot: Snapshot,
    pub(crate) language: Option<Language>,
    pub(crate) supported: bool,
    pub(crate) dirty: bool,
    pub(crate) encoding: Encoding,
}

#[derive(Debug)]
pub(crate) struct Caret {
    pub(crate) path: PathBuf,
    pub(crate) revision: u64,
    pub(crate) caret: Cursor,
    pub(crate) selection: Option<(Cursor, Cursor)>,
    pub(crate) visible: Range<usize>,
    pub(crate) other_visible: Option<Range<usize>>,
    pub(crate) cause: CaretCause,
    pub(crate) peek: bool,
}

#[derive(Debug)]
pub(crate) enum CaretCause {
    Typed(Option<Arc<str>>),
    Command,
    Pointer,
    Scroll,
}

#[derive(Debug)]
pub(crate) struct TextsState {
    pub(crate) docs: Arc<[Doc]>,
    pub(crate) caret: Option<Caret>,
}

#[derive(Debug)]
pub(crate) struct Placement {
    pub(crate) carets: Vec<(Cursor, Cursor)>,
    pub(crate) top: (Cursor, f64),
    pub(crate) left: f64,
    pub(crate) folds: Vec<(usize, usize)>,
}

impl Texts {
    pub(crate) fn apply(&mut self, path: PathBuf) {
        self.open.push(path.as_os_str().len() as u64);
    }
}
