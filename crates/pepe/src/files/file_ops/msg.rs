//! Сообщения `FileOps`, его ответы спросившему и итоги работы с диском.

use std::path::PathBuf;
use std::time::SystemTime;

use crate::app::ask::{Asker, Message, Ticket};
use crate::files::file_ops::FileOps;

/// Сообщение действиям с файлами дерева.
#[derive(Debug)]
pub(crate) enum FileOpsMsg {
    /// Новый файл или папка (`folder`) в каталоге `base`: поле имени в строке дерева.
    AskCreate { base: PathBuf, folder: bool },
    /// Переименовать `path` (имя `name`, папка ли `dir`): поле нового имени в его строке.
    AskRename {
        path: PathBuf,
        name: String,
        dir: bool,
    },
    /// Убрать `path` в корзину: вопрос, если правок под ним нет.
    AskTrash {
        path: PathBuf,
        name: String,
        dir: bool,
    },
    /// Перенести или скопировать (`copy`) пути `paths` в папку `dir`.
    Transfer {
        paths: Vec<PathBuf>,
        dir: PathBuf,
        copy: bool,
    },
    /// Ctrl+C и Ctrl+X (`cut`) в дереве: отмеченные пути `paths` запомнены до вставки.
    Clip { paths: Vec<PathBuf>, cut: bool },
    /// Ctrl+V в дереве: запомненное - в папку `dir`, вырезанное переносится.
    Paste { dir: PathBuf },
    /// Ctrl+Z (`back`) и Ctrl+Shift+Z в дереве.
    Undo { back: bool },
    /// Работа с диском кончилась: итог или текст отказа (`lost` упавшего потока - отказ).
    Done(Result<FileOpResult, String>),
    /// Есть ли в дереве скопированное или вырезанное до вставки: ответ `Clipped`.
    Clipped { asker: Asker<FileOps> },
    /// Ответ строки имени (`Prompt`) или окошка (`Popup`).
    Answered(Ticket, crate::app::Answer),
}

impl Message for FileOpsMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(FileOpsMsg::Answered(ticket, answer))
    }
}

/// Ответ `FileOps` по `Asker`.
#[derive(Debug)]
pub(crate) enum FileOpsAnswer {
    /// Есть ли что вставить.
    Clipped(bool),
}

/// Что сделано с файлом или каталогом на диске.
#[derive(Debug)]
pub(crate) enum FileOpResult {
    /// Создан файл или каталог (`true`); шаги отмены.
    Created(PathBuf, bool, Vec<Step>),
    /// Места назначения переноса или копирования проверены.
    DestinationsChecked(Transfer),
    /// Перенесено или скопировано (`copy`): пары прежнего и нового пути, отказы.
    Transferred {
        copy: bool,
        pairs: Vec<(PathBuf, PathBuf)>,
        failed: Vec<String>,
        undo: Vec<Step>,
    },
    /// Убран в корзину; шаги отмены.
    Trashed(PathBuf, Vec<Step>),
    /// Отмена или повтор сделаны.
    Undone(UndoOutcome),
}

/// Что делать с занятым или свободным местом назначения.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum CollisionPolicy {
    /// Место свободно (по проверке).
    Free,
    /// Место занято: спросить.
    Taken,
    /// Лечь под свободным именем копии ("имя копия.ext").
    Copy,
    /// Убрать занявшее в корзину и лечь на его место.
    Replace,
    Skip,
}

/// Один путь: откуда, куда и что делать с местом назначения.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Job {
    pub(crate) from: PathBuf,
    pub(crate) to: PathBuf,
    pub(crate) take: CollisionPolicy,
}

/// Перенос или копирование путей.
#[derive(Debug)]
pub(crate) struct Transfer {
    pub(crate) copy: bool,
    pub(crate) jobs: Vec<Job>,
}

/// Отпечаток файла или папки со всем содержимым: последняя правка, число путей, байты.
pub(crate) type Mark = (SystemTime, u64, u64);

/// Шаг на диске; сделанный, он даёт обратный себе шаг.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Step {
    Move {
        from: PathBuf,
        to: PathBuf,
    },
    /// Убрать в корзину, если отпечаток пути всё ещё `mark`.
    Trash {
        path: PathBuf,
        mark: Option<Mark>,
    },
    /// Вернуть из корзины (`id` - метка в ней) на место `path`.
    Restore {
        path: PathBuf,
        id: std::ffi::OsString,
    },
}

/// Итог отмены (`back`) или повтора: сделанное для дерева и вкладок, обратные шаги, несделанные
/// шаги и отказ.
#[derive(Debug)]
pub(crate) struct UndoOutcome {
    pub(crate) what: String,
    pub(crate) back: bool,
    pub(crate) effects: Vec<FileOpResult>,
    pub(crate) inverse: Vec<Step>,
    pub(crate) left: Vec<Step>,
    pub(crate) failed: Option<String>,
}
