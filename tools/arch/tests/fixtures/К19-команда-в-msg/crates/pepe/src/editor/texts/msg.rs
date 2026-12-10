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
    V0,
    V1,
    V2,
    V3,
    V4,
    V5,
    V6,
    V7,
    V8,
    V9,
    V10,
    V11,
    V12,
    V13,
    V14,
    V15,
    V16,
    V17,
    V18,
    V19,
    V20,
    V21,
    V22,
    V23,
    V24,
    V25,
    V26,
    V27,
    V28,
    V29,
    V30,
    V31,
    V32,
    Do(Cmd),
}

#[derive(Debug)]
pub(crate) enum Cmd {
    Copy,
    Cut,
    Paste,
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
