use std::path::PathBuf;

use pepe_core::{Snapshot, diff::LineChange};
use pepe_ui::git_status::GitStatus;

use crate::{
    exec::{Reply, work::Answer},
    highlighting::msg::FileLineColors,
};

#[derive(Debug)]
pub enum DiffsMsg {
    /// Показать изменения файла во вкладке "Сравнение".
    Compare(CompareRequest),
    /// Файл страницы вкладки записан.
    PageReady(CompareRequest, Answer<Result<PathBuf, String>>),
    /// Пришли версии файла на вопрос с этим номером.
    VersionsRead(u64, Answer<Result<Versions, String>>),
    /// Версии с этим номером вопроса сопоставлены.
    Compared(u64, Answer<Vec<LineChange>>),
    /// Пришли цвета прежней версии или новой.
    Colored(u64, Side, Reply<FileLineColors>),
    /// Пришёл список файлов, которые отличаются в двух коммитах.
    FilesListed(ComparedSource, Answer<Result<Vec<ComparedFile>, String>>),
}

/// Какие версии сравнивают.
#[derive(Clone, Debug, PartialEq)]
pub enum ComparedSource {
    /// Последний коммит и рабочая копия вместе с несохранённым.
    WorkingCopy,
    /// Два коммита; `None` - у первого коммита прежнего нет.
    Commits { old: Option<String>, new: String },
}

/// Изменённый файл: пути - от корня репозитория.
#[derive(Clone, Debug, PartialEq)]
pub struct ComparedFile {
    pub path: String,
    /// Прежний путь переименованного.
    pub original: Option<String>,
    pub status: GitStatus,
}

/// На каком изменении открыть файл.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StartAt {
    First,
    Last,
    /// Изменение с этим номером.
    Change(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompareRequest {
    pub source: ComparedSource,
    /// `None` - первый из изменённых.
    pub file: Option<ComparedFile>,
    pub start_at: StartAt,
    /// Не переносить клавиши во вкладку: файл выбран в списке.
    pub keeps_focus: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Old,
    New,
}

/// Версия файла.
#[derive(Clone, Debug)]
pub enum Version {
    Text(Snapshot),
    /// Файла в этой версии нет.
    Missing,
    /// Файл двоичный или слишком большой.
    Unreadable,
}

/// Прежняя и новая версии.
#[derive(Clone, Debug)]
pub struct Versions {
    pub old: Version,
    pub new: Version,
}
