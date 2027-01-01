//! Очередь команд git, которые меняют репозиторий. Идёт одна команда, остальные ждут; ход идущей
//! виден в строке статуса, и пока она только загружает или отправляет, её можно остановить.

use std::{collections::VecDeque, path::PathBuf, sync::Arc, time::Instant};

use pepe_lib::vcs::{
    remotes::RemoteBranch,
    repository::Operation,
    stop::{StopSwitch, stop_signal},
};
use pepe_ui::{draw::parts::WorkLook, text::UiText};

use super::{
    Vcs,
    branch_actions::BranchSwitch,
    msg::{CHANGE_STARTED, GitWrite, PushPlan, UnfinishedUpdate, VcsMsg, WriteResult, WriteStep},
    view::{RunningGitWrite, RunningGitWriteView},
};
use crate::{
    exec::{
        ComponentId, ComputeView, Cx, QuestionId, Reply, Responder, Service, TrackingReader,
        view::{WorkId, WorkRank, WorkView, Works},
        work::{Answer, Query, WorkQueue},
    },
    system::UserResult,
};

/// Зачем нужна запись: кому и что сказать, когда она кончится.
pub(super) enum Purpose {
    /// Попросил другой компонент: ответ - ему.
    Asked(Responder<Vcs>),
    /// Переход на ветку с этим именем.
    Switch(String),
    /// Загрузка ветки с сервера и перемотка на неё.
    Update(RemoteBranch),
    /// Конец прерванного обновления.
    FinishUpdate(Box<UnfinishedUpdate>),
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
    id: WorkId,
    root: PathBuf,
    purpose: Purpose,
    changes_files: bool,
    label: Option<UiText>,
    /// Подпись после первого шага.
    change_label: Option<UiText>,
    look: WorkLook,
    started_at: Instant,
    percent: Option<usize>,
    /// Есть, пока команду можно остановить и об этом ещё не просили.
    stop_switch: Option<StopSwitch>,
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

impl ComputeView<Works> for RunningWrite {
    fn compute_view(&self, _: &ComponentId, _: &mut TrackingReader) -> Vec<WorkView> {
        let work = self.label.map(|label| WorkView {
            id: self.id,
            label,
            look: self.look,
            rank: WorkRank::Requested,
            since: self.started_at,
            percent: self.percent.map(|percent| percent as u64),
            can_stop: self.stop_switch.is_some(),
            steps: None,
        });

        work.into_iter().collect()
    }
}

impl ComputeView<RunningGitWrite> for RunningWrite {
    fn compute_view(&self, _: &ComponentId, _: &mut TrackingReader) -> RunningGitWriteView {
        RunningGitWriteView {
            can_stop: self.stop_switch.is_some(),
        }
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
        let id = cx.new_work();
        let (stop_switch, stop_signal) = stop_signal();
        // Переключение ветки не останавливается, даже пока оно загружает её с сервера.
        let can_stop = write.can_stop() && purpose.target_branch().is_none();
        if !can_stop {
            stop_signal.start_change();
        }
        let running_write = RunningWrite {
            id,
            root: self.root.clone(),
            purpose,
            changes_files: write.changes_files,
            label: write.first_label.or(write.label),
            change_label: write.label,
            look: write.look,
            started_at: cx.now,
            percent: None,
            stop_switch: can_stop.then_some(stop_switch),
        };
        let root = self.root.clone();
        self.running_write
            .insert(ComponentId::Vcs, running_write, cx);
        let query = Query::with_progress(WorkQueue::GitWrites, move |system, report, _| {
            Box::new(write.run(system, &root, &stop_signal, report))
        });
        cx.query_with_progress(
            query.must_finish(),
            move |percent| match percent {
                CHANGE_STARTED => VcsMsg::ChangeStarted(id),
                percent => VcsMsg::WriteProgress(id, percent),
            },
            move |answer| VcsMsg::WriteFinished(id, answer),
        );
    }

    pub(super) fn write_progress(&mut self, id: WorkId, percent: usize, cx: &mut Cx<Self>) {
        if let Some(running_write) = self.running_write.get_mut(&ComponentId::Vcs, cx)
            && running_write.id == id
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

    /// Работа начала менять репозиторий: остановить её больше нельзя.
    pub(super) fn change_started(&mut self, id: WorkId, cx: &mut Cx<Self>) {
        if let Some(running_write) = self.running_write.get_mut(&ComponentId::Vcs, cx)
            && running_write.id == id
        {
            running_write.stop_switch = None;
            if running_write.label != running_write.change_label {
                running_write.label = running_write.change_label;
                running_write.percent = None;
            }
        }
    }

    /// Просит остановиться работу `id`, если она ещё идёт.
    pub(super) fn stop_work(&mut self, id: WorkId, cx: &mut Cx<Self>) {
        let is_running = |running_write: &RunningWrite| running_write.id == id;
        if (self.running_write.get(&ComponentId::Vcs)).is_some_and(is_running) {
            self.stop_write(cx);
        }
    }

    /// Просит остановиться идущую работу, если она ещё только загружает или отправляет.
    pub(super) fn stop_write(&mut self, cx: &mut Cx<Self>) {
        let stop_switch = (self.running_write.get_mut(&ComponentId::Vcs, cx))
            .and_then(|running_write| running_write.stop_switch.take());
        if let Some(stop_switch) = stop_switch {
            stop_switch.stop();
        }
    }

    /// Запись кончилась: репозиторий сменился, и очередь идёт дальше.
    pub(super) fn write_finished(
        &mut self,
        id: WorkId,
        answer: Answer<Box<(WriteResult, WriteStep)>>,
        cx: &mut Cx<Self>,
    ) {
        let is_current = |running_write: &RunningWrite| running_write.id == id;
        if !(self.running_write.get(&ComponentId::Vcs)).is_some_and(is_current) {
            return;
        }
        let Some(running_write) = self.running_write.remove(&ComponentId::Vcs, cx) else {
            return;
        };
        let (result, step) = match answer {
            Answer::Cached(finished) | Answer::Fresh(finished) => *finished,
            Answer::Failed => (Err(UiText::InternalError.into()), WriteStep::Change),
        };
        // Пока шла запись, открыли другой проект: его она не касается.
        let is_same_project = running_write.root == self.root;
        if is_same_project {
            match running_write.changes_files {
                true => {
                    let old_entries = self.repository.get(&()).map(|it| Arc::clone(&it.entries));
                    self.rewritten_entries = Some(old_entries.unwrap_or_default());
                    self.recheck_everything(cx)
                }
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
            Purpose::Update(branch) => self.handle_update_result(branch, (result, step), cx),
            Purpose::FinishUpdate(update) => self.update_finished(*update, result, cx),
            Purpose::MergeServer { then_push_to } => {
                self.server_merged(then_push_to, (result, step), cx)
            }
            Purpose::Apply(operation) => self.handle_merge_result(operation, (result, step), cx),
            Purpose::ShowServerCommits(_) if matches!(result, Ok(UserResult::Stopped)) => {
                cx.tell(UiText::WorkFetching, UiText::OperationStopped);
            }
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
