use std::{
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_lib::{
    infra::failure::Failure,
    vcs::{
        git::MergeRequest,
        merge_requests::{InfoRefusal, PreparedRequest, RequestHead, RequestInfo},
        remotes::{RemoteBranch, Remotes},
        repository::{Commit, LocalBranch, Operation},
        stop::StopSignal,
        unfinished_update::UpdateProgress,
    },
};
use winit::event::{MouseScrollDelta, TouchPhase};

use pepe_ui::{draw::parts::WorkLook, text::UiText};

use super::view::{ReviewedCommit, ReviewedFile};
use crate::{
    exec::{
        QuestionId, Reply, Responder,
        view::{OpenCause, WorkId},
        work::Answer,
    },
    popup::msg::PopupAnswer,
    requirements::msg::RequirementAnswer,
    system::{
        ClipboardRead, FileChange, FoundPointers, GitAnswer, Observer, ReviewCopy, StatusAnswer,
        System, UserResult, WatchEvent,
    },
};

/// Запрос, с которым закрыли окно, при следующем запуске.
#[derive(Clone, Debug, PartialEq)]
pub enum LeftRequest {
    /// На сервере его закрыли или слили.
    Closed,
    /// Его коммиты лежат в кэше.
    Cached(PreparedRequest),
    /// Коммитов в кэше нет; сведения - с прошлого раза.
    Lost(Option<RequestInfo>),
}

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
    /// Показать известные новые коммиты открытого запроса, а если о них не известно - проверить сразу.
    RefreshRequest,
    /// Показать в панели изменения или коммиты открытого запроса.
    ShowRequest(PanelView),
    /// F7 на последнем изменении: показать следующий (1) или прошлый (-1) файл запроса.
    NeighbourFile(PathBuf, isize),
    /// Пришли недавние запросы.
    RecentRequests(Answer<Vec<PreparedRequest>>),
    /// Список недавних записан.
    RequestsKept,
    /// Редактор запущен: открыть запрос по этой ссылке, с которым окно закрыли.
    RestoreRequest(String),
    /// Известно, что стало с этим запросом.
    LeftRequestChecked(Box<MergeRequest>, Answer<LeftRequest>),
    /// Этот запрос скачан заново или не скачался.
    LeftRequestPrepared(Answer<Result<PreparedRequest, Failure>>),
    /// Разложенный запрос показан: паника не отбросила отправленное компонентам.
    RequestShown,
    /// GitLab спрошен о названии запроса по ссылке: токен для этого есть.
    RequestInfoAsked(String),
    /// Пришли название и ветки запроса по ссылке от GitLab; `None` - токена нет.
    RequestInfoReceived(String, Answer<Result<Option<RequestInfo>, InfoRefusal>>),
    /// Запрос скачан или не скачался.
    RequestPrepared(Answer<Result<PreparedRequest, Failure>>),
    /// Пришёл последний коммит открытого запроса на сервере.
    RequestHeadReceived(Answer<Result<RequestHead, InfoRefusal>>),
    /// Скачаны новые коммиты открытого запроса; показан ещё прежний.
    NewCommitsReceived(Answer<Result<NewCommits, Failure>>),
    /// Пришло свежее состояние открытого запроса.
    RequestRefreshed(Answer<Result<PreparedRequest, Failure>>),
    /// Ссылки на зависимости в копии открытого запроса сверены.
    DependenciesChecked(Answer<Result<(), Failure>>),
    /// Есть ли ещё в кэше недавний запрос.
    RequestChecked(PreparedRequest, Answer<bool>),
    /// Можно ли показать этот запрос вместо открытого: о правках в нём спросили.
    RequestLeft(PreparedRequest, Reply<bool>),
    /// Запрос разложен в копии просмотра или не разложен.
    RequestLaidOut(PreparedRequest, Answer<Result<Arc<ReviewCopy>, Failure>>),
    /// Пришло, что поменял открытый запрос.
    Reviewed(Answer<Result<ReviewContents, Failure>>),
    /// Прочитанное из буфера обмена - окошку "Открыть MR" с этим номером и фильтру изменений.
    RequestPasted(u64, ClipboardRead),
    FilterPasted(u64, ClipboardRead),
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
        answer: Answer<GitAnswer>,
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
    /// Пришло, почему с установленным git редактор не работает.
    GitVersionChecked(Answer<Option<Failure>>),
    /// Открыть окошко веток или закрыть открытое.
    OpenBranches(OpenCause),
    /// Выбран пункт меню ветки; `None` - меню закрыли.
    BranchMenuChosen(ListedBranch, Option<BranchMenuItem>),
    /// Спросить, прервать ли начатое слияние.
    AskAbort,
    /// Известно, какие коммиты сравнивать: общий предок с веткой и её последний.
    BranchCompared(Answer<Result<(Option<String>, String), Failure>>),
    /// Выбрано, от чего отвести новую ветку.
    BaseChosen(Vec<BranchBase>, Reply<PopupAnswer>),
    BranchAnswered(BranchQuestion, Reply<PopupAnswer>),
    /// Пришло, сколько коммитов есть только на этой ветке, и её последний.
    DeletionChecked(String, Answer<Result<BranchRemains, Failure>>),
    /// Пришли ветки удалённого с этим именем, известные локально.
    KnownRemoteBranches(Answer<Option<Vec<RemoteBranch>>>),
    /// Пришли ветки удалённого с этим именем от его сервера.
    RemoteBranches(String, Answer<GitAnswer>),
    /// Выбрано, с каким из удалённых сделать действие.
    RemoteChosen(RemoteAction, Vec<String>, Reply<PopupAnswer>),
    /// Поставить запись другого компонента в очередь.
    Write(GitWrite, Responder<super::Vcs>),
    /// Спросивший отменил запись.
    WriteWithdrawn(QuestionId),
    /// Ход записи с этим номером в процентах.
    WriteProgress(WorkId, usize),
    WriteFinished(WorkId, Answer<Box<(WriteResult, WriteStep)>>),
    /// Загрузка кончилась, и запись с этим номером начала менять репозиторий.
    ChangeStarted(WorkId),
    /// Остановить идущую загрузку или отправку.
    StopWrite,
    /// Пришло, не прервано ли прежнее обновление ветки; после ответа делается само действие.
    UpdateChecked(Box<BranchChange>, Answer<Option<Box<UnfinishedUpdate>>>),
    /// Показать, что уйдёт на сервер, и отправить.
    Push,
    PushPlanned(Answer<Result<PushPlan, Failure>>),
    /// Забрать ветку с сервера.
    Update,
    RemoteAnswered(RemoteQuestion, Reply<PopupAnswer>),
    /// Пришли коммиты сервера, которых нет в ветке, и сколько их всего.
    ServerCommits(Answer<Result<(Vec<Commit>, usize), Failure>>),
    /// Страница открыта программой системы или не открылась.
    LinkOpened(Answer<Result<(), Failure>>),
    /// Прочитанное из буфера обмена - окошку с этим номером.
    Pasted(u64, ClipboardRead),
    /// Колесо над шапкой или подвалом панели файлов: прокручивает список запроса.
    Wheel((MouseScrollDelta, TouchPhase)),
}

/// Скачанный запрос `request` и чем он новее открытого.
#[derive(Clone, Debug)]
pub struct NewCommits {
    pub request: PreparedRequest,
    pub count: usize,
    /// Автор последнего коммита и когда он сделан; пусто - новых нет.
    pub last: String,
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
    /// Открытая ветка; пустая строка - открыт отдельный коммит или ветка `unnamed_branch`.
    pub current_branch: String,
    /// Открытая ветка, имя которой не в UTF-8, каким его показывают.
    pub unnamed_branch: Option<Arc<str>>,
    pub locals: Vec<LocalBranch>,
    pub operation: Option<Operation>,
    pub toplevel: PathBuf,
    /// Последний коммит; `None` - коммитов ещё нет.
    pub head: Option<String>,
    /// Стоит ли ветка на коммите, с которого git начинал последнее слияние (`ORIG_HEAD`): так
    /// бывает, когда слияние началось и не кончилось.
    pub is_at_original_head: bool,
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

    /// Имя открытой ветки, каким его показывают.
    pub fn shown_branch(&self) -> String {
        let unnamed_branch = self.unnamed_branch.as_ref();

        unnamed_branch.map_or_else(|| self.current_branch.clone(), |name| name.to_string())
    }

    /// Удалённый репозиторий, с которым обменивается текущая ветка.
    pub fn remote(&self) -> &str {
        self.remotes.of(&self.current_branch)
    }
}

/// Чем кончилась запись; `Err` - git не запустился.
pub type WriteResult = Result<UserResult, Failure>;

type WriteFn = Box<dyn FnOnce(&dyn System, &Path, &Observer) -> WriteResult + Send>;

/// Работа с репозиторием, которая идёт в очереди записи. Остановить её можно только на первом
/// шаге, пока она загружает или отправляет: прерванная запись рабочей копии, индекса или веток
/// оставила бы их недописанными.
pub struct GitWrite {
    /// Подпись в строке статуса; `None` - работа короткая, и её не показывают.
    pub label: Option<UiText>,
    /// Подпись первого шага, если она другая.
    pub first_label: Option<UiText>,
    /// Как рисуется ход.
    pub look: WorkLook,
    /// Меняет ли она файлы рабочей копии.
    pub changes_files: bool,
    /// Первый шаг, который можно прервать.
    stoppable_step: Option<WriteFn>,
    /// Останавливать первый шаг нельзя уже с его ста процентов.
    ends_when_sent: bool,
    change: Option<WriteFn>,
}

/// Шаг работы с репозиторием, которым она кончилась.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteStep {
    /// Загрузка или отправка: отказать мог сервер.
    Exchange,
    /// Запись рабочей копии, индекса или веток: сервера она не касается.
    Change,
}

/// Ход, который значит, что остановить работу больше нельзя: процентов столько не бывает.
pub(super) const CHANGE_STARTED: usize = 101;

impl GitWrite {
    fn with(stoppable_step: Option<WriteFn>, change: Option<WriteFn>) -> Self {
        GitWrite {
            label: None,
            first_label: None,
            look: WorkLook::Ring,
            changes_files: false,
            stoppable_step,
            ends_when_sent: false,
            change,
        }
    }

    /// Запись `run`, остановить которую нельзя; второй аргумент - корень проекта.
    pub fn new(
        run: impl FnOnce(&dyn System, &Path, &Observer) -> WriteResult + Send + 'static,
    ) -> Self {
        Self::with(None, Some(Box::new(run)))
    }

    /// Работа `run`, которую можно прервать в любом месте: рабочей копии, индекса и своих веток она
    /// не касается.
    pub fn stoppable(
        run: impl FnOnce(&dyn System, &Path, &Observer) -> WriteResult + Send + 'static,
    ) -> Self {
        Self::with(Some(Box::new(run)), None)
    }

    /// Отправка `run`. Прервать её можно, пока сервер не получил всего: неполное он отбрасывает, а
    /// получив всё, сдвигает ветку, даже если связь оборвалась.
    pub fn push(
        run: impl FnOnce(&dyn System, &Path, &Observer) -> WriteResult + Send + 'static,
    ) -> Self {
        GitWrite {
            ends_when_sent: true,
            ..Self::stoppable(run)
        }
    }

    /// Ставит перед записью загрузку `run` с подписью `label`. Её можно прервать, и если она не
    /// удалась или остановлена, запись не начинается.
    pub fn after_download(
        self,
        label: UiText,
        run: impl FnOnce(&dyn System, &Path, &Observer) -> WriteResult + Send + 'static,
    ) -> Self {
        GitWrite {
            first_label: Some(label),
            stoppable_step: Some(Box::new(run)),
            ..self
        }
    }

    /// Можно ли остановить работу, когда она начнётся.
    pub(super) fn can_stop(&self) -> bool {
        self.stoppable_step.is_some()
    }

    /// Выполняет работу в проекте `root`. Ход уходит в `report`, а просьба остановиться приходит
    /// через `stop_signal`; о том, что останавливать поздно, говорит ход `CHANGE_STARTED`.
    pub(super) fn run(
        self,
        system: &dyn System,
        root: &Path,
        stop_signal: &StopSignal,
        report: &dyn Fn(usize),
    ) -> (WriteResult, WriteStep) {
        let mut result = Ok(UserResult::Stopped);
        if let Some(run) = self.stoppable_step {
            let on_percent = |percent| {
                report(percent);
                if self.ends_when_sent && percent >= 100 && stop_signal.start_change() {
                    report(CHANGE_STARTED);
                }
            };
            let observer = Observer {
                on_percent: &on_percent,
                is_needed: &|| stop_signal.is_needed(),
            };
            result = run(system, root, &observer);
            if self.change.is_none() || !matches!(result, Ok(UserResult::Done { .. })) {
                return (result, WriteStep::Exchange);
            }
            if !stop_signal.start_change() {
                return (Ok(UserResult::Stopped), WriteStep::Exchange);
            }
            report(CHANGE_STARTED);
        }
        let observer = Observer {
            on_percent: report,
            is_needed: &|| true,
        };

        match self.change {
            Some(change) => (change(system, root, &observer), WriteStep::Change),
            None => (result, WriteStep::Exchange),
        }
    }

    pub fn shown_as(self, label: UiText) -> Self {
        GitWrite {
            label: Some(label),
            ..self
        }
    }

    /// Рисует ход загрузкой: значок, полоса, проценты.
    pub fn drawn_as_download(self) -> Self {
        GitWrite {
            look: WorkLook::Download,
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
        write!(f, "GitWrite({:?})", self.label)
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

/// Действие с веткой, перед которым проверяют, дописано ли прежнее обновление.
#[derive(Clone, Debug)]
pub enum BranchChange {
    /// Обновить ветку с этого удалённого.
    Update(String),
    /// Слить пару с сервера; с `then_push` - и отправить.
    MergeServer { remote: String, then_push: bool },
    /// Слить эту ветку.
    Merge(ListedBranch),
    /// Повторить или отменить коммит с этим хешем.
    Apply(Operation, String),
    /// Переключиться на ветку; с `remote` - сначала забрать её оттуда.
    Switch {
        name: String,
        remote: Option<String>,
    },
    /// Завести ветку от другой и переключиться на неё.
    Create { name: String, base: BranchBase },
}

/// Обновление ветки, которое git начал и не закончил.
#[derive(Clone, Debug, PartialEq)]
pub struct UnfinishedUpdate {
    pub branch: String,
    /// Коммит, на который переходила ветка.
    pub target: String,
    /// Сколько коммитов до него от нынешнего.
    pub commit_count: usize,
    pub progress: UpdateProgress,
}

/// О чём спрашивает окошко.
#[derive(Clone, Debug)]
pub enum RemoteQuestion {
    Push(PushPlan),
    /// Ветка разошлась со своей парой на сервере с этим именем: слить ли.
    Merge(String),
    /// Прервать ли это действие.
    Abort(Operation),
    /// Довести ли до конца прерванное обновление; второе - действие, которое его застало.
    FinishUpdate(Box<UnfinishedUpdate>, Box<BranchChange>),
    /// Коммиты сервера только показаны.
    ServerCommits,
}

/// Что есть у ветки, которую просят удалить.
#[derive(Clone, Debug)]
pub struct BranchRemains {
    /// Сколько её коммитов нет ни в одной другой ветке.
    pub count: usize,
    /// Последний коммит.
    pub hash: String,
    /// Ждут ли её правки, оставленные на ней при переключении.
    pub has_edits: bool,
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
    /// Удалить ли ветку, у которой `count` коммитов, каких больше нигде нет, или ждущие её правки.
    Delete {
        name: String,
        count: usize,
        hash: String,
    },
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

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use pepe_lib::vcs::stop::stop_signal;

    use super::*;
    use crate::system::RealSystem;

    fn done() -> WriteResult {
        Ok(UserResult::Done {
            output: String::new(),
            log: String::new(),
        })
    }

    /// Выполняет `write`; возвращает итог и ход. Остановиться просят, когда приходит ход `stops_at`.
    fn run(write: GitWrite, stops_at: usize) -> (WriteResult, Vec<usize>) {
        let system = RealSystem::new(None, Arc::new(|| {}));
        let (switch, signal) = stop_signal();
        let (switch, reports) = (Cell::new(Some(switch)), RefCell::new(Vec::new()));
        let report = |percent| {
            reports.borrow_mut().push(percent);
            if percent == stops_at
                && let Some(switch) = switch.take()
            {
                switch.stop();
            }
        };
        let (result, _) = write.run(&system, Path::new("/"), &signal, &report);

        (result, reports.into_inner())
    }

    /// Шаг, который сообщает ход и говорит, нужен ли он ещё после этого.
    fn step(
        percent: usize,
    ) -> impl FnOnce(&dyn System, &Path, &Observer) -> WriteResult + Send + 'static {
        move |_, _, observer| {
            (observer.on_percent)(percent);
            match (observer.is_needed)() {
                true => done(),
                false => Ok(UserResult::Stopped),
            }
        }
    }

    #[test]
    fn only_the_download_can_be_stopped() {
        let write = || GitWrite::new(step(20)).after_download(UiText::WorkFetching, step(10));
        let stopped = Ok(UserResult::Stopped);
        assert_eq!(run(write(), 0), (done(), vec![10, CHANGE_STARTED, 20]));
        assert_eq!(run(write(), 10), (stopped.clone(), vec![10]));
        assert_eq!(run(write(), 20).0, done(), "запись уже идёт");
        assert_eq!(run(GitWrite::new(step(20)), 20), (done(), vec![20]));
        assert!(write().can_stop() && !GitWrite::new(step(20)).can_stop());
        assert_eq!(run(GitWrite::stoppable(step(10)), 10), (stopped, vec![10]));
    }

    /// Загрузка успела кончиться, когда её попросили остановиться: запись всё равно не начинается.
    #[test]
    fn change_does_not_follow_a_finished_but_stopped_download() {
        let download = |_: &dyn System, _: &Path, observer: &Observer| {
            (observer.on_percent)(10);

            done()
        };
        let write = GitWrite::new(step(20)).after_download(UiText::WorkFetching, download);
        assert_eq!(run(write, 10), (Ok(UserResult::Stopped), vec![10]));
    }

    #[test]
    fn push_cannot_be_stopped_after_everything_is_sent() {
        let stopped = Ok(UserResult::Stopped);
        assert_eq!(run(GitWrite::push(step(99)), 99), (stopped, vec![99]));
        let sent = (done(), vec![100, CHANGE_STARTED]);
        assert_eq!(run(GitWrite::push(step(100)), CHANGE_STARTED), sent);
    }
}
