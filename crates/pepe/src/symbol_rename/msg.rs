use std::{collections::HashMap, path::PathBuf};

use pepe_core::{IndentationLayer, Snapshot, TextPosition};
use pepe_lib::infra::failure::Failure;

use crate::{
    disk::msg::{ClosedFileWrite, DiskReply},
    exec::{Reply, work::Answer},
    highlighting::msg::FileLineColors,
    popup::msg::PopupAnswer,
    servers::msg::ServerResponse,
    system::{ClipboardRead, FileStamp},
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

/// Чем занято место, которое переименует сервер.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlaceKind {
    Code,
    /// Строка кода, комментарий или текст без кода.
    Text,
}

/// Место имени в символах текста и новый текст на нём.
#[derive(Clone, Debug)]
pub struct PlannedPlace {
    pub(super) start: TextPosition,
    pub(super) end: TextPosition,
    pub(super) new_text: String,
    pub(super) kind: PlaceKind,
    /// Заменить ли это место.
    pub(super) is_checked: bool,
}

/// Места одного файла по порядку.
#[derive(Clone, Debug)]
pub struct PlannedFile {
    pub(super) path: PathBuf,
    pub(super) snapshot: Snapshot,
    /// Отметка прочитанного файла; `None` - файл открыт во вкладке.
    pub(super) stamp: Option<FileStamp>,
    /// Отступ закрытого файла из `.editorconfig`: у открытого он известен тексту.
    pub(super) editorconfig: IndentationLayer,
    pub(super) places: Vec<PlannedPlace>,
}

#[derive(Clone, Debug, Default)]
pub struct RenamePlan {
    pub(super) files: Vec<PlannedFile>,
}

/// Одна замена: место и текст на нём до неё и после.
#[derive(Clone, Debug)]
pub struct PlaceChange {
    pub(super) old: (TextPosition, TextPosition),
    pub(super) old_text: String,
    pub(super) new: (TextPosition, TextPosition),
    pub(super) new_text: String,
}

/// Файл до переименования и после него.
#[derive(Clone, Debug)]
pub struct RecordedFile {
    pub(super) path: PathBuf,
    pub(super) old_snapshot: Snapshot,
    pub(super) new_snapshot: Snapshot,
    pub(super) changes: Vec<PlaceChange>,
}

/// Закрытый файл с уже сделанными правками.
#[derive(Clone, Debug)]
pub struct ClosedFile {
    pub(super) write: ClosedFileWrite,
    pub(super) record: RecordedFile,
}

/// Выбранные замены, готовые к правке: открытые тексты и закрытые файлы.
#[derive(Debug, Default)]
pub struct PreparedRename {
    pub(super) texts: Vec<RecordedFile>,
    pub(super) closed: Vec<ClosedFile>,
    /// Текст, в котором начали, и конец нового имени в нём: туда встанет курсор.
    pub(super) caret: Option<(PathBuf, TextPosition)>,
}

/// Просьба отменить или вернуть переименование `group` во всех файлах; нажали в тексте `path`.
#[derive(Clone, Debug, PartialEq)]
pub struct RestoreRequest {
    pub group: u64,
    pub path: PathBuf,
    pub is_redo: bool,
}

/// Что стало с закрытым файлом к отмене переименования.
#[derive(Debug)]
pub enum RestoredFile {
    /// Имя в нём уже прежнее.
    Same,
    /// Файл такой, каким его оставило переименование.
    Ready(ClosedFile),
    /// Файл с тех пор изменён; число - сколько имён в нём уже не вернуть.
    Changed(ClosedFile, usize),
    Failed(Failure),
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
    Planned(u64, Answer<Result<RenamePlan, Failure>>),
    /// Сервер ответил, какие места затронет переименование, пока имя ещё набирают.
    PlacesForeseen {
        serial: u64,
        reply: Reply<ServerResponse>,
    },
    /// Цвета файла из плана с этим номером: по ним места в строках и комментариях отделяются от
    /// кода.
    ColorsReceived {
        serial: u64,
        path: PathBuf,
        reply: Reply<FileLineColors>,
    },
    /// Выбранные замены готовы.
    Prepared(u64, Answer<PreparedRename>),
    /// Отменить или вернуть переименование во всех файлах.
    Restore(RestoreRequest),
    /// В этом тексте переименование не последняя правка: историей его не вернуть.
    RestoreEdited(RestoreRequest),
    /// Закрытые файлы отменяемого переименования прочитаны.
    Restored(Answer<Vec<RestoredFile>>),
    /// Кончилась запись закрытого файла.
    FileWritten(PathBuf, Reply<DiskReply>),
    /// Писать ли поверх файлов, которые тем временем изменила другая программа.
    OverwriteAnswered(Reply<PopupAnswer>),
    Pasted(u64, ClipboardRead),
}
