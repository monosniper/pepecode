//! Очередь команд git, которые меняют репозиторий. Идёт одна команда, остальные ждут; ход идущей
//! виден в строке статуса, и нажатие на него её останавливает.

use std::{
    collections::VecDeque,
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use super::{Vcs, msg::VcsMsg, remote::PushPlan};
use crate::{
    exec::{
        ComponentId, ComputeView, Cx, QuestionId, Reply, Responder, Service, TrackingReader,
        view::{Activity, ActivityView, WorkIndicator},
        work::{Answer, Query, WorkQueue},
    },
    system::{Observer, System, UserResult},
};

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

/// Зачем нужна запись: кому и что сказать, когда она кончится.
pub(super) enum Purpose {
    /// Попросил другой компонент: ответ - ему.
    Asked(Responder<Vcs>),
    /// Переход на ветку с этим именем.
    Switch(String),
    /// Загрузка ветки с сервера и перемотка на неё.
    Update {
        branch: String,
    },
    /// Слияние с парой на сервере; с планом - чтобы потом отправить.
    MergeServer {
        then_push: bool,
    },
    Push(PushPlan),
    /// Прерывает начатое слияние.
    Abort,
}

pub(super) struct QueuedWrite {
    write: GitWrite,
    purpose: Purpose,
}

/// Идущая запись.
pub(super) struct RunningWrite {
    number: u64,
    root: PathBuf,
    purpose: Purpose,
    changes_files: bool,
    indicator: Option<WorkIndicator>,
    since: Instant,
    percent: Option<usize>,
    can_stop: bool,
    /// Живо, пока команду не попросили остановиться.
    keep_going: Option<Arc<()>>,
}

impl ComputeView<Activity> for RunningWrite {
    fn compute_view(&self, _: &ComponentId, _: &mut TrackingReader) -> Option<ActivityView> {
        Some(ActivityView {
            indicator: self.indicator?,
            since: self.since,
            percent: self.percent.map(|percent| percent as u64),
            can_stop: self.can_stop && self.keep_going.is_some(),
        })
    }
}

impl Service for Vcs {
    type Question = GitWrite;
    type Reply = WriteResult;

    fn question_msg(write: GitWrite, responder: Responder<Self>) -> VcsMsg {
        VcsMsg::Write(write, responder)
    }

    fn withdrawn_msg(id: QuestionId) -> VcsMsg {
        VcsMsg::WriteWithdrawn(id)
    }
}

impl Vcs {
    /// Ставит запись в очередь; если очередь пуста, запись начинается сразу.
    pub(super) fn enqueue(&mut self, write: GitWrite, purpose: Purpose, cx: &mut Cx<Self>) {
        self.waiting_writes
            .push_back(QueuedWrite { write, purpose });
        self.start_next_write(cx);
    }

    /// Спросивший передумал: запись, которая ещё не началась, не нужна.
    pub(super) fn write_withdrawn(&mut self, id: QuestionId) {
        self.waiting_writes.retain(
            |queued| !matches!(&queued.purpose, Purpose::Asked(responder) if responder.id() == id),
        );
    }

    fn start_next_write(&mut self, cx: &mut Cx<Self>) {
        if self.running_write.get(&ComponentId::Vcs).is_some() {
            return;
        }
        let Some(QueuedWrite { write, purpose }) = self.waiting_writes.pop_front() else {
            return;
        };
        self.write_count += 1;
        let number = self.write_count;
        let keep_going = Arc::new(());
        let is_needed = Arc::downgrade(&keep_going);
        let running = RunningWrite {
            number,
            root: self.root.clone(),
            purpose,
            changes_files: write.changes_files,
            indicator: write.indicator,
            since: cx.now,
            percent: None,
            can_stop: write.can_stop,
            keep_going: Some(keep_going),
        };
        let root = self.root.clone();
        self.running_write.insert(ComponentId::Vcs, running, cx);
        let query = Query::with_progress(WorkQueue::GitWrites, move |system, report, _| {
            let observer = Observer {
                on_percent: report,
                is_needed: &|| is_needed.strong_count() > 0,
            };

            (write.run)(system, &root, &observer)
        });
        cx.query_with_progress(
            query.must_finish(),
            move |percent| VcsMsg::WriteProgress(number, percent),
            move |answer| VcsMsg::WriteFinished(number, answer),
        );
    }

    pub(super) fn write_progress(&mut self, number: u64, percent: usize, cx: &mut Cx<Self>) {
        if let Some(running) = self.running_write.get_mut(&ComponentId::Vcs, cx)
            && running.number == number
        {
            running.percent = Some(percent);
        }
    }

    /// Нажали на ход записи: останавливает её, если это не опасно.
    pub(super) fn stop_write(&mut self, cx: &mut Cx<Self>) {
        if let Some(running) = self.running_write.get_mut(&ComponentId::Vcs, cx)
            && running.can_stop
        {
            running.keep_going = None;
        }
    }

    /// Запись кончилась: репозиторий сменился, и очередь идёт дальше.
    pub(super) fn write_finished(
        &mut self,
        number: u64,
        answer: Answer<WriteResult>,
        cx: &mut Cx<Self>,
    ) {
        let is_current = |running: &RunningWrite| running.number == number;
        if !(self.running_write.get(&ComponentId::Vcs)).is_some_and(is_current) {
            return;
        }
        let Some(running) = self.running_write.remove(&ComponentId::Vcs, cx) else {
            return;
        };
        let result = match answer {
            Answer::Cached(result) | Answer::Fresh(result) => result,
            Answer::Failed => Err(pepe_lib::infra::panics::internal_error().to_owned()),
        };
        // Пока шла запись, открыли другой проект: его она не касается.
        let is_same_project = running.root == self.root;
        if is_same_project {
            match running.changes_files {
                true => self.recheck_everything(cx),
                false => self.outdate(&[], true, cx),
            }
            self.ask_statuses(cx);
            self.ask_local_branches(cx);
        }
        match running.purpose {
            Purpose::Asked(responder) => cx.answer(responder, Reply::Answered(result)),
            _ if !is_same_project => {}
            Purpose::Switch(name) => self.switched(&name, result, cx),
            Purpose::Update { branch } => self.updated(branch, result, cx),
            Purpose::MergeServer { then_push } => self.server_merged(then_push, result, cx),
            Purpose::Push(plan) => self.pushed(plan, result, cx),
            Purpose::Abort => self.aborted(result, cx),
        }
        self.start_next_write(cx);
    }

    /// Открыт другой проект: ждущие записи относились к прежнему. Спросившим отвечает отзыв.
    pub(super) fn forget_waiting_writes(&mut self, cx: &mut Cx<Self>) {
        for queued in std::mem::take(&mut self.waiting_writes) {
            if let Purpose::Asked(responder) = queued.purpose {
                cx.answer(responder, Reply::Withdrawn);
            }
        }
    }
}

pub(super) type WaitingWrites = VecDeque<QueuedWrite>;
