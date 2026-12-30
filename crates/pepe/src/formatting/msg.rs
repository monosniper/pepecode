use std::{ops::Range, path::PathBuf};

use pepe_core::diff::TextEdits;
use pepe_lib::format::FormatError;

use crate::{
    disk::msg::Overwrite,
    exec::{Reply, work::Answer},
    popup::msg::PopupAnswer,
    servers::msg::ServerResponse,
};

/// Чем кончился запуск программы.
#[derive(Clone, Debug)]
pub enum ProgramAnswer {
    Edits(TextEdits),
    /// Программа `program` лежит в проекте, и можно ли её запускать, пользователя ещё не спрашивали.
    NeedsPermission {
        program: PathBuf,
    },
}

/// Форматирование, которое ждёт разрешения запускать программу проекта.
#[derive(Clone, Debug)]
pub struct AwaitedFormat {
    pub path: PathBuf,
    pub lines: Option<Range<usize>>,
    /// Файл записывают: после форматирования он пишется ещё раз.
    pub is_save: bool,
}

#[derive(Debug)]
pub enum FormattingMsg {
    /// Отформатировать показанный текст или выделенное в нём.
    Format,
    /// Текст записывают, а его язык форматируется при сохранении: отформатировать и записать.
    BeforeSave { path: PathBuf, overwrite: Overwrite },
    /// Правки готовы, или форматирование не удалось.
    Finished {
        path: PathBuf,
        serial: u64,
        answer: Answer<Result<ProgramAnswer, FormatError>>,
    },
    /// Ответ, запускать ли программы проекта.
    PermissionAnswered(Reply<PopupAnswer>),
    ServerAnswered {
        path: PathBuf,
        serial: u64,
        reply: Reply<ServerResponse>,
    },
}
