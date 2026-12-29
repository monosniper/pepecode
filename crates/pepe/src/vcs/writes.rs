//! Очередь команд git, которые меняют репозиторий. Идёт одна команда, остальные ждут; ход идущей
//! виден в строке статуса, и нажатие на него её останавливает.

use std::{collections::VecDeque, path::PathBuf, sync::Arc, time::Instant};

use pepe_lib::vcs::{remotes::RemoteBranch, repository::Operation};

use super::{
    Vcs,
    branch_actions::BranchSwitch,
    msg::{GitWrite, PushPlan, VcsMsg, WriteResult},
};
use crate::{
    exec::{
        ComponentId, ComputeView, Cx, QuestionId, Reply, Responder, Service, TrackingReader,
        view::{Activity, ActivityView, WorkIndicator},
        work::{Answer, Query, WorkQueue},
    },
    system::Observer,
};

/// Зачем нужна запись: кому и что сказать, когда она кончится.
pub(super) enum Purpose {
    /// Попросил другой компонент: ответ - ему.
    Asked(Responder<Vcs>),
    /// Переход на ветку с этим именем.
    Switch(String),
    /// Загрузка ветки с сервера и перемотка на неё.
    Update(RemoteBranch),
    /// Слияние с парой на сервере; с `then_push_to` - чтобы потом отправить этому удалённому.
    MergeServer {
        then_push_to: Option<String>,
    },
    /// Слияние своей ветки, перенос или отмена коммита.
    Apply(Operation),
    /// Загрузка ветки, чтобы показать её коммиты.
    ShowServerCommits(RemoteBranch),
    Push(PushPlan),
    /// Прерывает начатое слияние.
    Abort,
    /// Загрузка веток удалённого с этим именем.
    Fetch(String),
    /// Новая ветка с этим именем; `switches` - на неё и переключаются.
    Create {
        name: String,
        switches: bool,
    },
    /// Новое имя ветки.
    Rename(String),
    Delete {
        name: String,
        hash: String,
    },
    /// Содержимое этого файла из Git LFS.
    PullLfs(PathBuf),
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
    started_at: Instant,
    percent: Option<usize>,
    can_stop: bool,
    /// Живо, пока команду не попросили остановиться.
    keep_going: Option<Arc<()>>,
}

impl Purpose {
    /// Ветка, на которую переключает запись.
    fn target_branch(&self) -> Option<&String> {
        match self {
            Purpose::Switch(name)
            | Purpose::Create {
                name,
                switches: true,
            } => Some(name),
            _ => None,
        }
    }
}

impl ComputeView<Activity> for RunningWrite {
    fn compute_view(&self, _: &ComponentId, _: &mut TrackingReader) -> Option<ActivityView> {
        Some(ActivityView {
            indicator: self.indicator?,
            since: self.started_at,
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

    /// Идущее переключение ветки в открытом проекте.
    pub(super) fn running_switch(&self) -> Option<BranchSwitch> {
        let running_write = self.running_write.get(&ComponentId::Vcs);
        let running_write = running_write.filter(|it| it.root == self.root)?;

        Some(BranchSwitch::new(
            running_write.purpose.target_branch()?.clone(),
            running_write.started_at,
        ))
    }

    /// Спросивший передумал: запись, которая ещё не началась, не нужна.
    pub(super) fn write_withdrawn(&mut self, id: QuestionId) {
        self.waiting_writes.retain(|queued_write| {
            !matches!(&queued_write.purpose, Purpose::Asked(responder) if responder.id() == id)
        });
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
        let running_write = RunningWrite {
            number,
            root: self.root.clone(),
            purpose,
            changes_files: write.changes_files,
            indicator: write.indicator,
            started_at: cx.now,
            percent: None,
            can_stop: write.can_stop,
            keep_going: Some(keep_going),
        };
        let root = self.root.clone();
        self.running_write
            .insert(ComponentId::Vcs, running_write, cx);
        let query = Query::with_progress(WorkQueue::GitWrites, move |system, report, _| {
            let observer = Observer {
                on_percent: report,
                is_needed: &|| is_needed.strong_count() > 0,
            };

            write.run(system, &root, &observer)
        });
        cx.query_with_progress(
            query.must_finish(),
            move |percent| VcsMsg::WriteProgress(number, percent),
            move |answer| VcsMsg::WriteFinished(number, answer),
        );
    }

    pub(super) fn write_progress(&mut self, number: u64, percent: usize, cx: &mut Cx<Self>) {
        if let Some(running_write) = self.running_write.get_mut(&ComponentId::Vcs, cx)
            && running_write.number == number
        {
            running_write.percent = Some(percent);
            if let Purpose::PullLfs(path) = &running_write.purpose {
                let path = path.clone();
                self.lfs_pull_progress(&path, percent, cx);
            }
        }
    }

    /// Идёт ли сейчас скачивание файла `path`.
    pub(super) fn is_running_pull(&self, path: &PathBuf) -> bool {
        let running_write = self.running_write.get(&ComponentId::Vcs);

        running_write
            .is_some_and(|it| matches!(&it.purpose, Purpose::PullLfs(pulled) if pulled == path))
    }

    /// Убирает из очереди скачивание файла `path`, которое ещё не началось.
    pub(super) fn withdraw_pull(&mut self, path: &PathBuf) {
        self.waiting_writes.retain(|queued_write| {
            !matches!(&queued_write.purpose, Purpose::PullLfs(pulled) if pulled == path)
        });
    }

    /// Нажали на ход записи: останавливает её, если это не опасно.
    pub(super) fn stop_write(&mut self, cx: &mut Cx<Self>) {
        if let Some(running_write) = self.running_write.get_mut(&ComponentId::Vcs, cx)
            && running_write.can_stop
        {
            running_write.keep_going = None;
        }
    }

    /// Запись кончилась: репозиторий сменился, и очередь идёт дальше.
    pub(super) fn write_finished(
        &mut self,
        number: u64,
        answer: Answer<WriteResult>,
        cx: &mut Cx<Self>,
    ) {
        let is_current = |running_write: &RunningWrite| running_write.number == number;
        if !(self.running_write.get(&ComponentId::Vcs)).is_some_and(is_current) {
            return;
        }
        let Some(running_write) = self.running_write.remove(&ComponentId::Vcs, cx) else {
            return;
        };
        let result = match answer {
            Answer::Cached(result) | Answer::Fresh(result) => result,
            Answer::Failed => Err(pepe_lib::infra::panics::internal_error().to_owned()),
        };
        // Пока шла запись, открыли другой проект: его она не касается.
        let is_same_project = running_write.root == self.root;
        if is_same_project {
            match running_write.changes_files {
                true => self.recheck_everything(cx),
                false => self.outdate(&[], true, cx),
            }
            self.ask_statuses(cx);
            self.ask_local_branches(cx);
            if running_write.purpose.target_branch().is_some() {
                self.finish_branch_switch();
            }
        }
        match running_write.purpose {
            Purpose::Asked(responder) => cx.answer(responder, Reply::Answered(result)),
            _ if !is_same_project => {}
            Purpose::Switch(name) => self.handle_switch_result(&name, result, cx),
            Purpose::Update(branch) => self.handle_update_result(branch, result, cx),
            Purpose::MergeServer { then_push_to } => self.server_merged(then_push_to, result, cx),
            Purpose::Apply(operation) => self.handle_merge_result((operation, false), result, cx),
            Purpose::ShowServerCommits(pair) => self.read_server_commits(pair, &result, cx),
            Purpose::Push(plan) => self.pushed(plan, result, cx),
            Purpose::Abort => self.aborted(result, cx),
            Purpose::Fetch(remote) => self.fetched(&remote, result, cx),
            Purpose::Create { name, .. } => self.handle_creation_result(&name, result, cx),
            Purpose::Rename(name) => self.renamed(&name, result, cx),
            Purpose::PullLfs(path) => self.handle_pull_result(&path, result, cx),
            Purpose::Delete { name, hash } => self.handle_deletion_result(&name, &hash, result, cx),
        }
        self.start_next_write(cx);
    }

    /// Открыт другой проект: ждущие записи относились к прежнему. Спросившим отвечает отзыв.
    pub(super) fn forget_waiting_writes(&mut self, cx: &mut Cx<Self>) {
        for queued_write in std::mem::take(&mut self.waiting_writes) {
            if let Purpose::Asked(responder) = queued_write.purpose {
                cx.answer(responder, Reply::Withdrawn);
            }
        }
    }
}

pub(super) type WaitingWrites = VecDeque<QueuedWrite>;
