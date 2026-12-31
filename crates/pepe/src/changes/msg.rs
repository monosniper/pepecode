use pepe_lib::{
    infra::failure::Failure,
    vcs::{path::RepoPath, points::SavedPoint, status::LineTotals},
};
use std::{collections::BTreeMap, path::PathBuf};

use pepe_core::{Snapshot, diff::LineChange};
use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    diffs::msg::ComparedFile,
    exec::{Reply, work::Answer},
    highlighting::msg::FileLineColors,
    popup::msg::PopupAnswer,
    system::{ClipboardRead, GitAnswer},
    vcs::{msg::WriteResult, view::CommittedFile},
};

#[derive(Debug)]
pub enum ChangesMsg {
    /// Открыть вкладку "Изменения" и поставить курсор в сообщение; если он уже там - вернуть
    /// дерево файлов.
    Toggle,
    /// Поставить курсор в сообщение, открыв вкладку, если она закрыта.
    ShowMessage,
    /// Закоммитить с набранным сообщением и отправить.
    CommitAndPush,
    /// Узнать о последнем коммите, чтобы дополнить его или отменить.
    AskLastCommit(LastCommitPurpose),
    /// Отменить коммит с этим хешем, если он всё ещё последний.
    UndoLastCommit(String),
    /// Пришло, сколько строк изменено; число - номер состояния репозитория, о котором спросили.
    Totals(u64, Answer<Option<ChangeTotals>>),
    /// Файлы добавлены в индекс или убраны из него.
    IndexChanged(Reply<WriteResult>),
    /// Сдвинутые подмодули убраны из индекса.
    SubmodulesUnstaged(Reply<WriteResult>),
    /// Коммит кончился.
    Committed(CommitRequest, Reply<WriteResult>),
    /// Отказ хука: повторить коммит с хуками или без них.
    RepeatCommit {
        without_hooks: bool,
    },
    /// Пришло, каков последний коммит.
    LastCommit(LastCommitRequest, Answer<Result<LastCommit, Failure>>),
    AmendAnswered(LastCommit, Reply<PopupAnswer>),
    Undone(String, Reply<WriteResult>),
    /// Пришли сообщения последних коммитов, новые первыми.
    PastMessages(Answer<Vec<String>>),
    /// Пришло сообщение, которое git заготовил для начатого слияния.
    MergeMessage(Answer<Option<String>>),
    RevertAnswered(RepoPath, Reply<PopupAnswer>),
    Reverted(Reply<WriteResult>),
    /// Колесо над шапкой или подвалом панели: прокручивает список.
    Wheel((MouseScrollDelta, TouchPhase)),
    /// Соседний файл показан не текстом: перехода к его изменению не будет.
    NoTextToJump,
    /// F7, Shift+F7: к следующему (1) или прошлому (-1) изменению показанного текста.
    Jump(isize),
    /// Нажали отметку изменения с этим номером в тексте.
    ShowChange(PathBuf, usize),
    /// Пришёл прежний текст файла, который git знает как `source`.
    OldText {
        path: PathBuf,
        source: OldTextSource,
        answer: Answer<Result<ReadOldText, Failure>>,
    },
    /// Текст `revision` сравнен с прежним.
    Compared {
        path: PathBuf,
        revision: u64,
        old: Snapshot,
        answer: Answer<Vec<LineChange>>,
    },
    /// Пришли цвета прежнего текста для окошка изменения.
    OldColors(Reply<FileLineColors>),
    /// В тексте запроса на слияние развернули строки без изменений под этой строкой.
    Unfolded(PathBuf, usize),
    /// Пришли цвета прежнего текста файла запроса.
    RequestColors(PathBuf, Reply<FileLineColors>),
    /// Пришли авторы строк прежнего текста файла запроса.
    OldBlamed(PathBuf, CommittedFile, Answer<GitAnswer>),
    /// Пришли точки, новые первыми.
    Points(Answer<Result<Vec<SavedPoint>, Failure>>),
    PointMade(PointPurpose, Reply<WriteResult>),
    /// Выбрано, с чем сравнивать рабочую копию: с коммитом или с одной из точек.
    SourceChosen(Vec<SavedPoint>, Reply<PopupAnswer>),
    /// Пришло, что изменилось с точки, чей коммит назван.
    SinceFiles(String, Answer<Result<Vec<FileSincePoint>, Failure>>),
    RevertAllAnswered(String, Reply<PopupAnswer>),
    RevertedAll(Reply<WriteResult>),
    /// Прочитанное из буфера обмена - сообщению.
    Pasted(ClipboardRead),
}

/// Где лежит прежний текст файла: коммит и имя, под которым файл в нём записан.
#[derive(Clone, Debug, PartialEq)]
pub struct OldTextSource {
    pub commit: String,
    pub name: RepoPath,
}

/// Прочитанный прежний текст.
#[derive(Clone, Debug)]
pub struct ReadOldText {
    pub text: OldText,
    /// Чем он отличается от прежнего текста, к которому относятся развёрнутые строки.
    pub shift: Vec<LineChange>,
}

/// Файл, каким он записан в коммите.
#[derive(Clone, Debug)]
pub enum OldText {
    Known(Snapshot),
    /// Файла тогда не было.
    Missing,
    /// Файл двоичный или слишком большой.
    Unreadable,
}

/// Сколько строк добавлено и удалено в файлах: в индексе, в рабочей копии и в новых. Пути - от
/// корня репозитория.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChangeTotals {
    pub staged: BTreeMap<RepoPath, LineTotals>,
    pub unstaged: BTreeMap<RepoPath, LineTotals>,
    /// Новые файлы: `git status` называет новую директорию целиком.
    pub untracked: BTreeMap<RepoPath, usize>,
    /// Новых файлов больше, чем в `untracked`.
    pub is_untracked_cut: bool,
}

/// Файл, который изменился с точки, и сколько в нём добавлено и удалено строк.
#[derive(Clone, Debug, PartialEq)]
pub struct FileSincePoint {
    pub file: ComparedFile,
    pub lines: LineTotals,
}

/// Зачем ставится точка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointPurpose {
    /// По кнопке.
    Manual,
    /// Изменения приняты: дальше считать от неё.
    Accept,
}

/// Какой коммит просили.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommitRequest {
    pub message: String,
    pub amends: bool,
    pub without_hooks: bool,
    pub then_push: bool,
}

/// Зачем спросили о последнем коммите.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastCommitPurpose {
    Amend,
    Undo,
}

/// Просьба о последнем коммите: `expected_hash` - каким он был, когда о нём попросили.
#[derive(Clone, Debug, PartialEq)]
pub struct LastCommitRequest {
    pub purpose: LastCommitPurpose,
    pub expected_hash: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LastCommit {
    pub hash: String,
    pub message: String,
    pub is_pushed: bool,
    /// Есть ли коммит до него.
    pub has_parent: bool,
}
