//! Сообщения `FileOps` и его ответы спросившему.

use crate::app::ask::{Asker, Message, Ticket};
use crate::files::file_ops::FileOps;

/// Сообщение действиям с файлами дерева.
#[derive(Debug)]
pub(crate) enum FileOpsMsg {
    /// Есть ли в дереве скопированное или вырезанное до вставки: ответ `Clipped`.
    Clipped { asker: Asker<FileOps> },
}

impl Message for FileOpsMsg {
    fn answered(_: Ticket, _: crate::app::Answer) -> Option<Self> {
        None
    }
}

/// Ответ `FileOps` по `Asker`.
#[derive(Debug)]
pub(crate) enum FileOpsAnswer {
    /// Есть ли что вставить.
    Clipped(bool),
}
