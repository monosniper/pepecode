use std::{path::PathBuf, sync::Arc};

use pepe_ui::syntax::Colors;

use crate::{
    exec::{QuestionId, Responder, work::Answer},
    system::ParseResult,
};

/// Цвета строк файла, куски которого показаны вне его вкладки. Вопрос, заданный последним,
/// отвечается первым: список спрашивает снизу вверх.
#[derive(Debug)]
pub struct Question {
    pub path: PathBuf,
    /// Куски взяты из открытых текстов, а не с диска.
    pub from_tabs: bool,
}

/// Цвета по строкам; `None` - их нет: языка нет, файл не читается или велик.
pub type FileTint = Option<Arc<Colors>>;

#[derive(Debug)]
pub enum ParseMsg {
    /// Разбор текста `revision`.
    Parsed {
        path: PathBuf,
        revision: u64,
        answer: Answer<Result<ParseResult, String>>,
    },
    /// Поставлены грамматики: все тексты разбираются заново.
    Restart,
    Ask(Question, Responder<super::Parse>),
    /// Вопрос снят спросившим.
    Withdrawn(QuestionId),
}

#[derive(Debug)]
pub enum ParseEvent {
    /// Подсветка не удалась: текст для строки статуса.
    Failed(String),
}
