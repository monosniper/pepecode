use std::{path::PathBuf, sync::Arc};

use pepe_ui::syntax::FileHighlight;

use crate::{
    exec::{QuestionId, Responder, work::Answer},
    system::ParseResult,
};

/// Цвета строк файла, куски которого показаны вне его вкладки. Вопрос, заданный последним,
/// отвечается первым: список спрашивает снизу вверх.
#[derive(Debug)]
pub struct FileColorsRequest {
    pub path: PathBuf,
    /// Куски взяты из открытых текстов, а не с диска.
    pub from_tabs: bool,
}

/// Цвета по строкам; `None` - их нет: языка нет, файл не читается или велик.
pub type FileLineColors = Option<Arc<FileHighlight>>;

#[derive(Debug)]
pub enum HighlightingMsg {
    /// Разбор текста `revision`.
    Parsed {
        path: PathBuf,
        revision: u64,
        answer: Answer<Result<ParseResult, String>>,
    },
    /// Поставлены грамматики: все тексты разбираются заново.
    Restart,
    Ask(FileColorsRequest, Responder<super::Highlighting>),
    /// Вопрос отменён спросившим.
    Withdrawn(QuestionId),
}

#[derive(Debug)]
pub enum HighlightingEvent {
    /// Подсветка не удалась: текст для строки статуса.
    Failed(String),
}
