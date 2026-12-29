use std::{
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_lib::vcs::{
    merge_requests::{InfoRefusal, PreparedRequest, RequestInfo},
    remotes::{RemoteBranch, Remotes},
    repository::{Commit, LocalBranch, Operation},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use pepe_ui::text::{UiText, t};

use super::view::{ReviewedCommit, ReviewedFile};
use crate::{
    exec::{
        Msg, QuestionId, Reply, Responder,
        view::{OpenCause, WorkIndicator},
        work::Answer,
    },
    popup::msg::PopupAnswer,
    requirements::msg::RequirementAnswer,
    system::{
        ClipboardRead, FileChange, FoundPointers, GitOutput, Observer, ReviewCopy, StatusAnswer,
        System, UserResult, WatchEvent,
    },
};

#[derive(Debug)]
pub enum VcsMsg {
    /// Показать или скрыть колонку авторов строк.
    Blame,
    /// Повторить в текущей ветке коммит с этим хешем.
    PickCommit(String),
    /// Отменить коммит с этим хешем новым коммитом.
    RevertCommit(String),
    /// Открыть окошко "Открыть MR" или закрыть открытое.
    OpenRequests,
    /// Закрыть запрос на слияние: вернуть рабочую копию.
    CloseRequest,
    /// Показать в панели изменения или коммиты открытого запроса.
    ShowRequest(PanelView),
    /// F7 на последнем изменении: показать следующий (1) или прошлый (-1) файл запроса.
    NeighbourFile(PathBuf, isize),
    /// Пришли недавние запросы.
    RecentRequests(Answer<Vec<PreparedRequest>>),
    /// Список недавних записан.
    RequestsKept,
    /// GitLab спрошен о названии запроса по ссылке: токен для этого есть.
    RequestInfoAsked(String),
    /// Пришли название и ветки запроса по ссылке от GitLab; `None` - токена нет.
    RequestInfoReceived(String, Answer<Result<Option<RequestInfo>, InfoRefusal>>),
    /// Запрос скачан или не скачался.
    RequestPrepared(Answer<Result<PreparedRequest, String>>),
    /// Пришло свежее состояние запроса, открытого из кэша.
    RequestRefreshed(Answer<Result<PreparedRequest, String>>),
    /// Есть ли ещё в кэше недавний запрос.
    RequestChecked(PreparedRequest, Answer<bool>),
    /// Можно ли показать этот запрос вместо открытого: о правках в нём спросили.
    RequestLeft(PreparedRequest, Reply<bool>),
    /// Запрос разложен в копии просмотра или не разложен.
    RequestLaidOut(PreparedRequest, Answer<Result<Arc<ReviewCopy>, String>>),
    /// Пришло, что поменял открытый запрос.
    Reviewed(Answer<Result<ReviewContents, String>>),
    /// Прочитанное из буфера обмена - окошку "Открыть MR" с этим номером и фильтру изменений.
    RequestPasted(u64, ClipboardRead),
    FilterPasted(ClipboardRead),
    LocalBranches(Answer<LocalBranches>),
    /// Пришли состояния файлов на вопрос с этим номером.
    Statuses(u64, Answer<StatusAnswer>),
    /// Пришли указатели Git LFS, которые лежат в этой директории.
    LfsPointersFound(PathBuf, Answer<FoundPointers>),
    /// Скачать содержимое файла из Git LFS.
    PullLfs(PathBuf),
    /// Остановить скачивание этого файла.
    CancelLfsPull(PathBuf),
    /// Пришли авторы строк текста `revision`.
    Blamed {
        path: PathBuf,
        revision: u64,
        answer: Answer<GitOutput>,
    },
    /// Пришли файлы, которые различаются в прежнем и новом HEAD проекта `root`.
    HeadMoved {
        root: PathBuf,
        answer: Answer<Vec<FileChange>>,
    },
    /// Что-то сменилось в каталоге `.git`.
    GitDirChanged(WatchEvent),
    /// `Requirements` ответил, установлена ли программа git.
    RequirementAnswered(Reply<RequirementAnswer>),
    /// Открыть окошко веток или закрыть открытое.
    OpenBranches(OpenCause),
    /// Выбран пункт меню ветки; `None` - меню закрыли.
    BranchMenuChosen(ListedBranch, Option<BranchMenuItem>),
    /// Спросить, прервать ли начатое слияние.
    AskAbort,
    /// Известно, какие коммиты сравнивать: общий предок с веткой и её последний.
    BranchCompared(Answer<Result<(Option<String>, String), String>>),
    /// Выбрано, от чего отвести новую ветку.
    BaseChosen(Vec<BranchBase>, Reply<PopupAnswer>),
    BranchAnswered(BranchQuestion, Reply<PopupAnswer>),
    /// Пришло, сколько коммитов есть только на этой ветке, и её последний.
    DeletionChecked(String, Answer<Result<(usize, String), String>>),
    /// Пришли ветки удалённого с этим именем, известные локально.
    KnownRemoteBranches(String, Answer<GitOutput>),
    /// Пришли ветки удалённого с этим именем от его сервера.
    RemoteBranches(String, Answer<GitOutput>),
    /// Выбрано, с каким из удалённых сделать действие.
    RemoteChosen(RemoteAction, Vec<String>, Reply<PopupAnswer>),
    /// Поставить запись другого компонента в очередь.
    Write(GitWrite, Responder<super::Vcs>),
    /// Спросивший отменил запись.
    WriteWithdrawn(QuestionId),
    /// Ход записи с этим номером в процентах.
    WriteProgress(u64, usize),
    WriteFinished(u64, Answer<WriteResult>),
    /// Остановить идущую запись.
    StopWrite,
    /// Показать вывод программы окошком.
    ShowOutput(OutputState),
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
    /// Прочитанное из буфера обмена - окошку с этим номером.
    Pasted(u64, ClipboardRead),
    /// Колесо над шапкой или подвалом панели файлов: прокручивает список запроса.
    Wheel((MouseScrollDelta, TouchPhase)),
}

/// Вкладка панели файлов у открытого запроса на слияние.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelView {
    Files,
    Commits,
}

/// Что поменял запрос на слияние: файлы и коммиты.
#[derive(Clone, Debug, Default)]
pub struct ReviewContents {
    pub files: Vec<ReviewedFile>,
    pub commits: Vec<ReviewedCommit>,
}

/// Текущая ветка проекта (пустая строка - её нет), локальные ветки от свежих к старым, начатое
/// действие, корень рабочей копии и каталоги, в которых git всё это хранит.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalBranches {
    pub current_branch: String,
    pub locals: Vec<LocalBranch>,
    pub operation: Option<Operation>,
    pub toplevel: PathBuf,
    /// Последний коммит; `None` - коммитов ещё нет.
    pub head: Option<String>,
    /// Удалённые репозитории.
    pub remotes: Remotes,
    /// Основная ветка на сервере текущей ветки.
    pub main_branch: Option<RemoteBranch>,
    pub git_dirs: Vec<PathBuf>,
}

impl LocalBranches {
    pub fn has_repo(&self) -> bool {
        !self.git_dirs.is_empty()
    }

    pub fn current(&self) -> Option<&LocalBranch> {
        (self.locals.iter()).find(|branch| branch.name == self.current_branch)
    }

    /// Удалённый репозиторий, с которым обменивается текущая ветка.
    pub fn remote(&self) -> &str {
        self.remotes.of(&self.current_branch)
    }
}

/// Чем кончилась запись; `Err` - git не запустился.
pub type WriteResult = Result<UserResult, String>;

type WriteFn = Box<dyn FnOnce(&dyn System, &Path, &Observer) -> WriteResult + Send>;

/// Работа с репозиторием, которая идёт в очереди записи.
pub struct GitWrite {
    /// Подпись в строке статуса; `None` - работа короткая, и её не показывают.
    pub indicator: Option<WorkIndicator>,
    /// Можно ли остановить её посередине: незаконченная она ничего не портит.
    pub can_stop: bool,
    /// Меняет ли она файлы рабочей копии.
    pub changes_files: bool,
    run: WriteFn,
}

impl GitWrite {
    /// Работа `run`; второй аргумент - корень проекта.
    pub fn new(
        run: impl FnOnce(&dyn System, &Path, &Observer) -> WriteResult + Send + 'static,
    ) -> Self {
        GitWrite {
            indicator: None,
            can_stop: false,
            changes_files: false,
            run: Box::new(run),
        }
    }

    /// Одна команда git.
    pub fn command<const N: usize>(arguments: [&str; N]) -> Self {
        let arguments = arguments.map(str::to_owned);

        Self::new(move |system, root, observer| {
            system.git_for_user(root, &arguments.each_ref().map(|it| &**it), None, observer)
        })
    }

    /// Выполняет работу в проекте `root`.
    pub(super) fn run(self, system: &dyn System, root: &Path, observer: &Observer) -> WriteResult {
        (self.run)(system, root, observer)
    }

    pub fn shown_as(self, indicator: WorkIndicator) -> Self {
        GitWrite {
            indicator: Some(indicator),
            ..self
        }
    }

    pub fn stoppable(self) -> Self {
        GitWrite {
            can_stop: true,
            ..self
        }
    }

    pub fn changing_files(self) -> Self {
        GitWrite {
            changes_files: true,
            ..self
        }
    }
}

impl fmt::Debug for GitWrite {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "GitWrite({:?})", self.indicator)
    }
}

/// Что уйдёт на сервер.
#[derive(Clone, Debug, PartialEq)]
pub struct PushPlan {
    /// Ветка на сервере, в которую уйдёт одноимённая своя.
    pub target: RemoteBranch,
    /// Последний известный коммит ветки на сервере; `None` - на сервере её нет.
    pub server_hash: Option<String>,
    /// Последние неотправленные коммиты, новые сверху.
    pub commits: Vec<Commit>,
    pub ahead: usize,
    /// Сколько коммитов сервера ещё не забрано.
    pub behind: usize,
}

/// Действие с удалённым репозиторием.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteAction {
    Push,
    Update,
    Fetch,
}

/// О чём спрашивает окошко.
#[derive(Clone, Debug)]
pub enum RemoteQuestion {
    Push(PushPlan),
    /// Ветка разошлась со своей парой на сервере с этим именем: слить ли.
    Merge(String),
    /// Прервать ли это действие.
    Abort(Operation),
    /// Коммиты сервера только показаны.
    ServerCommits,
}

/// Действие окошка: надпись и сообщение, которое оно шлёт.
#[derive(Debug)]
pub struct OutputAction {
    pub label: UiText,
    pub make_msg: fn() -> Msg,
}

/// Что показать в окошке вывода.
#[derive(Debug)]
pub struct OutputState {
    pub title: String,
    pub detail: String,
    pub lines: Vec<String>,
    pub note: Option<UiText>,
    pub actions: Vec<OutputAction>,
}

impl OutputState {
    pub fn of_git(title: UiText, log: &str) -> Self {
        OutputState {
            title: t(title).into(),
            detail: String::new(),
            lines: log.lines().map(str::to_owned).collect(),
            note: None,
            actions: Vec::new(),
        }
    }
}

/// О чём спрашивает окошко про ветку.
#[derive(Clone, Debug)]
pub enum BranchQuestion {
    /// Что делать с правками при переходе; `has_leave` - можно ли оставить их на прежней ветке.
    Switch {
        name: String,
        /// С какого удалённого её забрать; `None` - ветка локальная.
        remote: Option<String>,
        has_leave: bool,
    },
    /// Удалить ли ветку, чьих коммитов больше нигде нет.
    Delete { name: String, hash: String },
}

/// Ветка в списке окошка.
#[derive(Clone, Debug, PartialEq)]
pub struct ListedBranch {
    pub name: String,
    /// Удалённый репозиторий, если локально ветки нет.
    pub remote: Option<String>,
    pub is_current: bool,
    /// Открыта в другой рабочей копии.
    pub is_in_worktree: bool,
    pub ahead: usize,
    pub behind: usize,
    /// Номера символов имени, совпавших с набранным.
    pub matched_letters: Vec<usize>,
}

/// Пункт меню ветки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchMenuItem {
    Switch,
    NewFrom,
    Merge,
    Compare,
    Rename,
    Delete,
}

/// От чего отводят новую ветку.
#[derive(Clone, Debug, PartialEq)]
pub enum BranchBase {
    Current,
    /// Основная ветка сервера: перед этим её забирают.
    Main(RemoteBranch),
    /// Другая локальная ветка.
    Local(String),
    /// Ветка, которая есть только на сервере.
    Remote(RemoteBranch),
}
