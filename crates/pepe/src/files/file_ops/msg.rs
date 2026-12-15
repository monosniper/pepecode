//! Сообщения `FileOps` и его ответы спросившему.

use std::path::PathBuf;

use pepe_lib::files::file_undo::FileOpResult;

use crate::app::ask::{Asker, Message, Ticket};
use crate::files::file_ops::FileOps;

/// Сообщение действиям с файлами дерева.
#[derive(Debug)]
pub(crate) enum FileOpsMsg {
    /// Новый файл или папка (`folder`) в каталоге `base`: поле имени в строке дерева.
    AskCreate { base: PathBuf, folder: bool },
    /// Переименовать `path` (имя `name`, папка ли `dir`): поле нового имени в его строке.
    AskRename {
        path: PathBuf,
        name: String,
        dir: bool,
    },
    /// Убрать `path` в корзину: вопрос, если правок под ним нет.
    AskTrash {
        path: PathBuf,
        name: String,
        dir: bool,
    },
    /// Перенести или скопировать (`copy`) пути `paths` в папку `dir`.
    Transfer {
        paths: Vec<PathBuf>,
        dir: PathBuf,
        copy: bool,
    },
    /// Ctrl+C и Ctrl+X (`cut`) в дереве: отмеченные пути `paths` запомнены до вставки.
    Clip { paths: Vec<PathBuf>, cut: bool },
    /// Ctrl+V в дереве: запомненное - в папку `dir`, вырезанное переносится.
    Paste { dir: PathBuf },
    /// Ctrl+Z (`back`) и Ctrl+Shift+Z в дереве.
    Undo { back: bool },
    /// Работа с диском кончилась: итог или текст отказа (`lost` упавшего потока - отказ).
    Done(Result<FileOpResult, String>),
    /// Есть ли в дереве скопированное или вырезанное до вставки: ответ `Clipped`.
    Clipped { asker: Asker<FileOps> },
    /// Ответ строки имени (`Prompt`) или окошка (`Popup`).
    Answered(Ticket, crate::app::Answer),
}

impl Message for FileOpsMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(FileOpsMsg::Answered(ticket, answer))
    }
}

/// Ответ `FileOps` по `Asker`.
#[derive(Debug)]
pub(crate) enum FileOpsAnswer {
    /// Есть ли что вставить.
    Clipped(bool),
}
