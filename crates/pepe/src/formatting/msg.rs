use std::{ops::Range, path::PathBuf};

use pepe_core::diff::TextEdits;
use pepe_lib::format::{FormatError, ProjectCode};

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
    /// Форматирование исполнило бы код проекта с каталогом `directory`, а можно ли это,
    /// пользователь не решил.
    NeedsPermission {
        code: ProjectCode,
        directory: PathBuf,
    },
}

/// Форматирование, которое ждёт разрешения запускать программу проекта.
#[derive(Clone, Debug)]
pub struct AwaitedFormat {
    pub path: PathBuf,
    pub lines: Option<Range<usize>>,
    /// Файл записывают: после форматирования он пишется ещё раз.
    pub is_save: bool,
    /// Что исполнилось бы и каталог проекта, которому нужно разрешение.
    pub code: ProjectCode,
    pub directory: PathBuf,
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
