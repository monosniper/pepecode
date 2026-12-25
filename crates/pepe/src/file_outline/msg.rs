use std::path::PathBuf;

use pepe_core::TextPosition;

use super::view::FileSymbolsView;
use crate::exec::work::Answer;

#[derive(Debug)]
pub enum FileOutlineMsg {
    /// Объявления файла собраны по дереву разбора.
    DeclarationsFound {
        path: PathBuf,
        answer: Answer<FileSymbolsView>,
    },
    /// Поставить курсор на место `at` текста, каким он был в ревизии `revision`; столбец - в
    /// символах. При `is_aside` файл открывается в соседней панели.
    GoTo {
        path: PathBuf,
        revision: u64,
        at: TextPosition,
        is_aside: bool,
    },
}
