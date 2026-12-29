use std::{path::PathBuf, sync::Arc};

use pepe_core::Snapshot;
use pepe_lib::infra::failure::Failure;
use pepe_ui::syntax::FileHighlight;

use crate::{
    exec::{QuestionId, Responder, work::Answer},
    system::ParseResult,
};

/// Вопрос о цветах строк файла, куски которого показаны вне его вкладки. На вопрос, заданный
/// последним, ответ приходит первым, поэтому список спрашивает снизу вверх.
#[derive(Debug)]
pub struct FileColorsRequest {
    pub path: PathBuf,
    /// Куски взяты из открытого текста, а не с диска.
    pub from_tabs: bool,
    /// Другой текст этого файла, например прежний: цвета нужны ему, а не файлу.
    pub text: Option<Snapshot>,
}

/// Цвета по строкам. `None` - цветов нет: язык неизвестен, файл не читается или слишком велик.
pub type FileLineColors = Option<Arc<FileHighlight>>;

#[derive(Debug)]
pub enum HighlightingMsg {
    /// Разобран текст ревизии `revision`.
    Parsed {
        path: PathBuf,
        revision: u64,
        answer: Answer<Result<ParseResult, Failure>>,
    },
    /// Установлены грамматики: все тексты нужно разобрать заново.
    Restart,
    Ask(FileColorsRequest, Responder<super::Highlighting>),
    /// Спросивший отменил вопрос.
    Withdrawn(QuestionId),
}

#[derive(Debug)]
pub enum HighlightingEvent {
    /// Подсветить не удалось; текст показывает строка статуса.
    Failed(String),
}
