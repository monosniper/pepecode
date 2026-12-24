use std::{collections::HashMap, path::PathBuf};

use pepe_core::TextPosition;

use crate::{
    disk::msg::{ClosedFileWrite, DiskReply},
    exec::{Reply, work::Answer},
    popup::msg::PopupAnswer,
    servers::msg::ServerResponse,
    system::ClipboardRead,
};

/// Просьба переименовать символ. По номеру отбрасываются ответы на прежние просьбы.
#[derive(Clone, Debug, PartialEq)]
pub struct RenameRequest {
    pub(super) serial: u64,
    pub(super) path: PathBuf,
    /// Текст, в котором стоит символ.
    pub(super) revision: u64,
    pub(super) at: TextPosition,
}

/// Правки открытого текста ревизии `revision` в символах, от конца к началу.
#[derive(Debug)]
pub struct TextEdits {
    pub(super) path: PathBuf,
    pub(super) revision: u64,
    pub(super) edits: Vec<(TextPosition, TextPosition, String)>,
}

/// Закрытый файл с уже сделанными правками.
#[derive(Clone, Debug)]
pub struct ClosedFile {
    pub(super) write: ClosedFileWrite,
    pub(super) count: usize,
}

#[derive(Debug, Default)]
pub struct RenamePlan {
    pub(super) texts: Vec<TextEdits>,
    pub(super) closed: Vec<ClosedFile>,
}

#[derive(Debug)]
pub enum SymbolRenameMsg {
    /// Переименовать символ у курсора показанного текста.
    Start,
    /// Сервер ответил, что он переименует.
    TargetReceived(RenameRequest, Reply<ServerResponse>),
    /// Сервер прислал правки для просьбы с этим номером.
    EditsReceived {
        serial: u64,
        /// Ревизии открытых текстов в момент вопроса.
        revisions: HashMap<PathBuf, u64>,
        reply: Reply<ServerResponse>,
    },
    /// Правки разложены по открытым текстам и файлам.
    Planned(u64, Answer<Result<RenamePlan, String>>),
    /// Ответ окошка со списком файлов.
    PlanAnswered(u64, Reply<PopupAnswer>),
    /// Кончилась запись закрытого файла.
    FileWritten(PathBuf, Reply<DiskReply>),
    /// Писать ли поверх файлов, которые тем временем изменила другая программа.
    OverwriteAnswered(Reply<PopupAnswer>),
    Pasted(u64, ClipboardRead),
}
