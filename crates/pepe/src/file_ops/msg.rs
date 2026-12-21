use std::path::PathBuf;

use pepe_lib::files::{file_moves::Transfer, file_undo::FileOpResult};

use crate::{
    exec::{Reply, work::Answer},
    popup::msg::PopupAnswer,
    system::ClipboardRead,
};

/// Строка имени по номеру: чей это итог.
pub type NameFieldNumber = u64;

#[derive(Debug)]
pub enum FileOpsMsg {
    /// Поле имени нового файла или папки (`folder`) в каталоге `base`.
    Create { base: PathBuf, folder: bool },
    /// Поле нового имени в строке пути `path`; папка ли он - `dir`.
    Rename { path: PathBuf, dir: bool },
    /// Убрать в корзину: вопрос, если правок под путём нет.
    Trash { path: PathBuf, dir: bool },
    /// Перенести или скопировать (`copy`) пути в папку `dir`.
    Transfer {
        paths: Vec<PathBuf>,
        dir: PathBuf,
        copy: bool,
    },
    /// Запомнить пути до вставки; `cut` - вырезать.
    Clip { paths: Vec<PathBuf>, cut: bool },
    /// Запомненное - в папку `dir`.
    Paste { dir: PathBuf },
    /// Отменить (`back`) или повторить действие с файлами.
    Undo { undo: bool },
    /// Места переноса проверены; переноса нет - отказ словами.
    TransferPlan {
        name: Option<NameFieldNumber>,
        answer: Answer<Result<Transfer, String>>,
    },
    /// Работа с диском кончилась; `name` - поле имени, которое её просило.
    Done {
        name: Option<NameFieldNumber>,
        answer: Answer<Result<FileOpResult, String>>,
    },
    /// Отмена или повтор (`back`) кончились.
    Undone {
        undo: bool,
        answer: Answer<FileOpResult>,
    },
    /// Ответ, убрать ли путь в корзину.
    TrashAnswer {
        path: PathBuf,
        answer: Reply<PopupAnswer>,
    },
    /// Ответ о занятом месте переноса с этим номером.
    CollisionAnswer {
        number: u64,
        answer: Reply<PopupAnswer>,
    },
    /// Буфер обмена прочитан для поля имени.
    Pasted(NameFieldNumber, ClipboardRead),
}

#[derive(Debug)]
pub enum FileOpsEvent {
    /// Файл или папка переехали.
    Moved { old: PathBuf, new: PathBuf },
}
