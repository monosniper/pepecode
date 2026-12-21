//! Ядро редактора без окна и графики: буфер текста и его кодировка, состояние редактора и его
//! команды, поиск, дерево файлов проекта.

mod buffer;
pub mod cells;
mod editor;
mod encoding;
mod search;
mod tree;
mod word;

#[cfg(feature = "local-revisions")]
pub use buffer::local_revisions;
pub use buffer::{Buffer, Cursor, LARGEST, Snapshot, Spot, TextChange, joined};
pub use cells::TAB_WIDTH;
pub use editor::{Command, Editor, Fold, INLAY_SIZE, Inlay, Motion};
pub use encoding::{Encoding, decode};
pub use search::{BadPattern, Flags, Problem, Query};
pub use tree::{Entry, Node, Tree, is_outside_project};
pub use word::{is_word, word};
