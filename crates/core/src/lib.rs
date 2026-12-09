//! Ядро редактора без окна и графики: буфер текста и его кодировка, состояние редактора и его
//! команды, поиск, дерево файлов проекта.

mod buffer;
mod editor;
mod encoding;
mod search;
mod tree;
mod word;

pub use buffer::{Buffer, Change, Cursor, LARGEST, Snapshot, Spot};
pub use editor::{Command, Editor, Fold, Motion, TAB_WIDTH};
pub use encoding::{Encoding, decode};
pub use search::{BadPattern, Flags, Problem, Query};
pub use tree::{Entry, Node, Tree, foreign};
pub use word::{is_word, word};
