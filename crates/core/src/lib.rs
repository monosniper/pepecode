//! Ядро редактора без окна и графики: буфер текста и его кодировка, состояние редактора и его
//! команды, поиск, сравнение текстов, дерево файлов проекта.

pub mod bidi;
mod buffer;
pub mod cells;
pub mod diff;
mod editor;
mod encoding;
mod indentation;
pub mod merge_result;
mod search;
mod shown_name;
mod tree;
mod word;

#[cfg(feature = "local-revisions")]
pub use buffer::local_revisions;
pub use buffer::{
    Buffer, ByteChange, EditPoint, MAX_FILE_SIZE, Snapshot, TextChange, TextPosition, merge_changes,
};
pub use cells::TAB_WIDTH;
pub use editor::{
    CaretRange, Command, CommentMarks, EditHistory, Editor, Fold, Gap, INLAY_SIZE, Inlay, Motion,
    WrapWork, WrappedLines, shifted_fold,
};
pub use encoding::{FileEncoding, decode, is_binary};
pub use indentation::{INDENT_SIZES, IndentStyle, Indentation, IndentationLayer};
pub use search::{PatternError, PatternErrorKind, Query, SearchFlags};
pub use shown_name::{ShownName, shown_name, split_file_name, visible_path};
pub use tree::{DiskEntry, Node, Tree};
pub use word::{is_word, word_step_len};
