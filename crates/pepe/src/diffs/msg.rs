use std::path::PathBuf;

use pepe_core::{
    Snapshot,
    diff::LineChange,
    merge_result::{MergeSide, ResultBlock},
};
use pepe_lib::{
    infra::failure::Failure,
    vcs::{history::FileCommit, path::RepoPath},
};
use pepe_ui::git_status::GitStatus;

use crate::{
    exec::{Reply, work::Answer},
    highlighting::msg::FileLineColors,
    system::{ClipboardRead, GitAnswer},
    vcs::{msg::WriteResult, view::CommittedFile},
};

#[derive(Debug)]
pub enum DiffsMsg {
    /// Показать изменения файла во вкладке "Сравнение".
    Compare(CompareRequest),
    /// Файл страницы вкладки записан.
    PageReady(CompareRequest, Answer<Result<PathBuf, Failure>>),
    /// Пришли версии файла на вопрос с этим номером.
    VersionsRead(PathBuf, u64, Answer<Result<Versions, Failure>>),
    /// Версии с этим номером вопроса сопоставлены.
    Compared(PathBuf, u64, Answer<Vec<LineChange>>),
    /// Пришли цвета прежней версии или новой.
    Colored(PathBuf, u64, Side, Reply<FileLineColors>),
    /// Открыть окно "Слияние" на файле; `None` - на первом с конфликтами.
    Merge(Option<RepoPath>),
    MergeInfo(Answer<Option<MergeInfo>>),
    /// Прочитаны версии файла с конфликтом.
    ConflictRead(RepoPath, Answer<Result<Box<ConflictVersions>, Failure>>),
    /// Пришли цвета своей версии файла (0) или их (1).
    MergeColored(RepoPath, usize, Reply<FileLineColors>),
    /// Решённый файл отмечен в индексе.
    Solved(RepoPath, Reply<WriteResult>),
    /// Пришёл список файлов, которые отличаются в двух коммитах.
    FilesListed(
        PathBuf,
        ComparedSource,
        Answer<Result<Vec<ComparedFile>, Failure>>,
    ),
    /// Пришли авторы строк прежней версии или новой, записанной в этом коммите.
    Blamed(PathBuf, Side, CommittedFile, Answer<GitAnswer>),
    /// Показать историю файла или его строк.
    ShowHistory(HistoryRequest),
    /// Показать историю строки файла, каким он записан в коммите.
    ShowCommittedLine(CommittedFile, usize),
    /// Файл страницы вкладки "История" записан.
    HistoryPage(Answer<Result<PathBuf, Failure>>),
    /// Пришли коммиты истории.
    HistoryRead(PathBuf, Answer<Result<Vec<FileCommit>, Failure>>),
    /// Прочитанное из буфера обмена - полю поиска.
    HistoryPasted(PathBuf, ClipboardRead),
    /// Выбран пункт меню коммита с этим хешем.
    CommitMenuChosen(PathBuf, String, Option<CommitMenuItem>),
}

/// Чью историю показать.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryRequest {
    /// `None` - показанного файла.
    pub path: Option<PathBuf>,
    pub of: HistoryOf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryOf {
    File,
    /// Выделенные строки, а без выделения - строка курсора.
    Selection,
    /// Строка с этим номером.
    Line(usize),
}

/// Пункт меню коммита.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitMenuItem {
    Open,
    CopyHash,
    /// Повторить в текущей ветке.
    Pick,
    /// Отменить новым коммитом.
    Revert,
    /// Убрать последний коммит, правки оставить.
    Undo,
}

/// Какие версии сравнивают.
#[derive(Clone, Debug, PartialEq)]
pub enum ComparedSource {
    /// Последний коммит и рабочая копия вместе с несохранённым.
    WorkingCopy,
    /// Точка с этим коммитом и рабочая копия вместе с несохранённым.
    SincePoint(String),
    /// Два коммита; `None` - у первого коммита прежнего нет.
    Commits { old: Option<String>, new: String },
}

impl ComparedSource {
    /// Новая версия - рабочая копия: её можно править.
    pub fn is_working_copy(&self) -> bool {
        matches!(
            self,
            ComparedSource::WorkingCopy | ComparedSource::SincePoint(_)
        )
    }
}

/// Изменённый файл: пути - от корня репозитория.
#[derive(Clone, Debug, PartialEq)]
pub struct ComparedFile {
    pub path: RepoPath,
    /// Прежний путь переименованного.
    pub original: Option<RepoPath>,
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

/// Чьи изменения вливаются.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MergeInfo {
    /// Ветка или короткий хеш коммита.
    pub name: String,
    pub author: String,
    pub date: String,
}

/// Файл с конфликтом: три версии и слитый текст, где на месте конфликтов стоит общий предок.
#[derive(Clone, Debug)]
pub struct ConflictVersions {
    pub base: Snapshot,
    pub ours: Snapshot,
    pub theirs: Snapshot,
    /// Сторона, на которой файл удалён.
    pub missing_side: Option<MergeSide>,
    pub merged_text: Snapshot,
    pub blocks: Vec<ResultBlock>,
}
