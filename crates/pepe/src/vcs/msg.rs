use std::path::PathBuf;

use pepe_lib::vcs::repository::{Commit, LocalBranch, Operation};
use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    exec::{QuestionId, Reply, Responder, view::OpenCause, work::Answer},
    popup::msg::PopupAnswer,
    requirements::msg::RequirementAnswer,
    system::{ClipboardRead, GitOutput, PreparedReview, WatchEvent},
};

pub use super::{
    remote::{PushPlan, RemoteQuestion},
    writes::{GitWrite, WriteResult},
};

#[derive(Debug)]
pub enum VcsMsg {
    /// Это окно просмотра: показывает изменения от ревизии `base`; `label` - его название.
    ReviewWindow {
        base: String,
        label: Option<String>,
    },
    /// Показать или скрыть колонку авторов строк.
    Blame,
    /// Открыть строку ссылки на запрос в строке статуса; в окне просмотра - показать список
    /// изменённых файлов в панели.
    OpenReview,
    /// Пришли файлы, изменённые от ревизии просмотра: вывод `git diff --name-status`.
    ChangedFilesListed(Answer<GitOutput>),
    LocalBranches(Answer<LocalBranches>),
    /// Пришли состояния файлов на вопрос с этим номером.
    Statuses(u64, Answer<GitOutput>),
    /// Пришли авторы строк текста `revision`.
    Blamed {
        path: PathBuf,
        revision: u64,
        answer: Answer<GitOutput>,
    },
    /// Пришли строки текста `revision`, изменённые от ревизии просмотра.
    Diffed {
        path: PathBuf,
        revision: u64,
        answer: Answer<GitOutput>,
    },
    /// F7, Shift+F7: к следующему (1) или прошлому (-1) изменённому месту показанного текста.
    Jump(isize),
    /// Что-то сменилось в каталоге `.git`.
    GitDirChanged(WatchEvent),
    /// `Requirements` ответил, установлена ли программа git.
    RequirementAnswered(Reply<RequirementAnswer>),
    /// Открыть окошко веток по действию `origin`: для перехода (`checkout`) или просмотра.
    OpenBranches {
        origin: OpenCause,
        checkout: bool,
    },
    /// Пришли ветки origin, известные локально.
    KnownRemoteBranches(Answer<GitOutput>),
    /// Пришли ветки origin с сервера.
    RemoteBranches(Answer<GitOutput>),
    /// Поставить запись другого компонента в очередь.
    Write(GitWrite, Responder<super::Vcs>),
    /// Спросивший отменил запись.
    WriteWithdrawn(QuestionId),
    /// Ход записи с этим номером в процентах.
    WriteProgress(u64, usize),
    WriteFinished(u64, Answer<WriteResult>),
    /// Остановить идущую запись.
    StopWrite,
    /// Показать, что уйдёт на сервер, и отправить.
    Push,
    PushPlanned(Answer<Result<PushPlan, String>>),
    /// Забрать ветку с сервера.
    Update,
    RemoteAnswered(RemoteQuestion, Reply<PopupAnswer>),
    /// Пришли коммиты сервера, которых нет в ветке, и сколько их всего.
    ServerCommits(Answer<Result<(Vec<Commit>, usize), String>>),
    /// Страница открыта программой системы или не открылась.
    LinkOpened(Answer<Result<(), String>>),
    /// Подготовка рабочего каталога просмотра начала шаг с этим номером.
    Step(usize),
    /// Рабочий каталог просмотра готов.
    Prepared(Answer<PreparedReview>),
    /// Окно просмотра закрылось либо не открылось: тогда здесь причина.
    Launched(Answer<Result<(), String>>),
    /// Прочитанное из буфера обмена - окошку с этим номером.
    Pasted(u64, ClipboardRead),
    /// Прочитанное из буфера обмена - строке ссылки с этим номером.
    LinkPasted(u64, ClipboardRead),
    /// Колесо над шапкой или подвалом панели файлов: прокручивает список изменённых файлов.
    Wheel((MouseScrollDelta, TouchPhase)),
}

/// Текущая ветка проекта (пустая строка - её нет), локальные ветки от свежих к старым, начатое
/// действие, корень рабочей копии и каталоги, в которых git всё это хранит.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalBranches {
    pub current_branch: String,
    pub locals: Vec<LocalBranch>,
    pub operation: Option<Operation>,
    pub toplevel: PathBuf,
    pub git_dirs: Vec<PathBuf>,
}

impl LocalBranches {
    pub fn has_repo(&self) -> bool {
        !self.git_dirs.is_empty()
    }

    pub fn current(&self) -> Option<&LocalBranch> {
        (self.locals.iter()).find(|branch| branch.name == self.current_branch)
    }
}
