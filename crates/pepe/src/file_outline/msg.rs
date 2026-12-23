use std::path::PathBuf;

use pepe_core::TextPosition;
use winit::event::{MouseScrollDelta, TouchPhase};

use super::view::FileSymbolsView;
use crate::exec::work::Answer;

#[derive(Debug)]
pub enum FileOutlineMsg {
    /// Показать структуру в панели файлов и поставить в неё фокус; если он уже там - свернуть
    /// панель.
    TogglePanel,
    /// Объявления файла собраны по дереву разбора.
    DeclarationsFound {
        path: PathBuf,
        answer: Answer<FileSymbolsView>,
    },
    /// Поставить курсор на место `at` текста, каким он был в ревизии `revision`; столбец - в
    /// символах. При `aside` файл открывается в соседней панели.
    GoTo {
        path: PathBuf,
        revision: u64,
        at: TextPosition,
        aside: bool,
    },
    /// Колесо над шапкой или подвалом панели.
    Wheel((MouseScrollDelta, TouchPhase)),
}
