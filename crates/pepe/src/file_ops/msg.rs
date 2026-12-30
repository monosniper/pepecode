use std::path::PathBuf;

use pepe_lib::{
    files::{file_moves::Transfer, file_undo::FileOpResult},
    infra::failure::Failure,
};

use crate::{
    exec::{Reply, work::Answer},
    popup::msg::PopupAnswer,
    system::ClipboardRead,
};

/// Номер поля имени: по нему итог работы находит поле, которое её просило.
pub type NameFieldNumber = u64;

#[derive(Debug)]
pub enum FileOpsMsg {
    /// Открыть поле имени новой директории в каталоге `base`.
    CreateFolder { base: PathBuf },
    /// Открыть поле нового имени в строке пути `path`.
    Rename { path: PathBuf, is_dir: bool },
    /// Убрать пути в корзину, спросив об этом; у каждого - директория ли это. Если под каким-то
    /// есть несохранённые правки - отказать.
    Trash(Vec<(PathBuf, bool)>),
    /// Перенести или скопировать (`copy`) пути в директорию `dir`.
    Transfer {
        paths: Vec<PathBuf>,
        dir: PathBuf,
        copy: bool,
    },
    /// Запомнить пути до вставки; `is_cut` - они вырезаны, а не скопированы.
    Clip { paths: Vec<PathBuf>, is_cut: bool },
    /// Вставить запомненное в директорию `dir`.
    Paste { dir: PathBuf },
    /// Отменить последнее действие с файлами.
    Undo,
    /// Повторить отменённое.
    Redo,
    /// Места переноса проверены; вместо переноса может прийти причина отказа.
    TransferPlan {
        name: Option<NameFieldNumber>,
        answer: Answer<Result<Transfer, Failure>>,
    },
    /// Работа с диском кончилась; `name` - поле имени, которое её просило.
    Done {
        name: Option<NameFieldNumber>,
        answer: Answer<Result<FileOpResult, Failure>>,
    },
    /// Отмена (`is_undo`) или повтор кончились.
    Undone {
        is_undo: bool,
        answer: Answer<FileOpResult>,
    },
    /// Пользователь ответил, убирать ли пути в корзину.
    TrashAnswered {
        paths: Vec<PathBuf>,
        answer: Reply<PopupAnswer>,
    },
    /// Пользователь ответил о занятом месте переноса с этим номером.
    CollisionAnswered {
        number: u64,
        answer: Reply<PopupAnswer>,
    },
    /// Буфер обмена прочитан для поля имени.
    Pasted(NameFieldNumber, ClipboardRead),
}

#[derive(Debug)]
pub enum FileOpsEvent {
    /// Файл или директория переехали.
    Moved { old: PathBuf, new: PathBuf },
}
