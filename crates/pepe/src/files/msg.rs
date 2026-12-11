//! Сообщения `Files`: проект и чтение каталогов дерева.

use std::path::PathBuf;

use pepe_core::Entry;

use crate::app::ask::{Message, Ticket};

/// Сообщение дереву файлов.
#[derive(Debug)]
pub(crate) enum FilesMsg {
    /// Прочитать каталог `dir`; `quiet` - сверка, о которой не просили: без знака работы,
    /// нечитаемый каталог - пустой.
    List { dir: PathBuf, quiet: bool },
    /// Каталог прочитан потоком: `seq` - номер чтения, `loud` - чтение начинало знак работы.
    Listed {
        dir: PathBuf,
        seq: u64,
        entries: Result<Vec<Entry>, String>,
        loud: bool,
    },
    /// Открыть проект с этим корнем.
    OpenProject(PathBuf),
}

impl Message for FilesMsg {
    fn answered(_: Ticket, _: crate::app::Answer) -> Option<Self> {
        None
    }
}
