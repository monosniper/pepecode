//! Ядро редактора без окна и графики: буфер текста, состояние редактора и его команды,
//! поиск, дерево файлов проекта.

mod buffer;
mod editor;
mod search;
mod tree;

pub use buffer::{Buffer, Cursor, Snapshot};
pub use editor::{Command, Editor, Motion, is_word};
pub use search::Query;
pub use tree::{Entry, Node, Tree};
