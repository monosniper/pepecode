//! Обмен с сервером: "Обновить ветку" забирает коммиты и перематывает ветку, "Отправить" показывает,
//! что уйдёт, и отправляет. Пара ветки на сервере - ветка её удалённого репозитория с тем же именем:
//! ветку, которая следит за чужой, нельзя отправить туда случайно.

use std::path::Path;

use pepe_lib::{
    infra::{panics::internal_error, process::LOCAL_TIMEOUT},
    log,
    vcs::{
        remote::{RemoteRefusal, new_request_link, refusal},
        remotes::RemoteBranch,
        repository::{COMMIT_FORMAT, Commit, Operation, commits, is_protected},
    },
};
use pepe_ui::{
    draw::Icon,
    text::{Phrase, UiText, shown, t},
};

use super::{
    Vcs,
    msg::{BranchChange, GitWrite, PushPlan, RemoteAction, RemoteQuestion, VcsMsg, WriteResult},
    title_anchor::title_anchor,
    toasts::{ToastAction, ToastNote, ToastState, ToastTitle, ToastTopic},
    view::abort_label,
    writes::Purpose,
};
use crate::{
    exec::{
        Cx, Reply,
        input::KeyAction,
        view::{Point, WorkIndicator},
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    popup::{
        Popup,
        msg::{
            Anchor, Item, ItemIcon, MenuRequest, PopupAnswer, PopupQuestion, PopupRequest,
            QuestionAside, QuestionOption, QuestionRow,
        },
    },
    status::msg::StatusMsg,
    system::{Observer, System, UserResult},
};

const PUSH_PLAN: RequestSlot = RequestSlot::new("push-plan");
pub(super) const SERVER_COMMITS: RequestSlot = RequestSlot::new("server-commits");
const DIALOG: RequestSlot = RequestSlot::new("remote-dialog");
const REMOTE_MENU: RequestSlot = RequestSlot::new("remote-menu");

/// Сколько коммитов перечисляет окошко; об остальных говорит последняя строка.
const MAX_SHOWN_COMMITS: usize = 100;

/// Варианты окошка отправки и слияния.
const CANCEL: usize = 0;
const ACCEPT: usize = 1;
const REPLACE: usize = 2;

/// Последний известный коммит ветки сервера.
fn server_hash(system: &dyn System, root: &Path, branch: &RemoteBranch) -> Option<String> {
    let reference = branch.reference();
    let arguments = ["rev-parse", "--verify", "-q", &reference];
    let hash = system.git(root, &arguments, LOCAL_TIMEOUT).ok()?;

    Some(hash.trim().to_owned())
}

/// Сколько коммитов есть только у нас и только в `pair` с сервера.
fn distance(system: &dyn System, root: &Path, pair: &str) -> Result<(usize, usize), String> {
    let range = format!("HEAD...{pair}");
    let arguments = ["rev-list", "--left-right", "--count", &range, "--"];
    let output = system.git(root, &arguments, LOCAL_TIMEOUT)?;
    let mut counts = (output.split_whitespace()).map(|count| count.parse().unwrap_or(0));

    Ok((counts.next().unwrap_or(0), counts.next().unwrap_or(0)))
}

fn last_commits(system: &dyn System, root: &Path, range: &[&str]) -> Result<Vec<Commit>, String> {
    let limit = format!("-n{MAX_SHOWN_COMMITS}");
    let arguments = [&["log", COMMIT_FORMAT, &limit], range, &["--"]].concat();

    Ok(commits(&system.git(root, &arguments, LOCAL_TIMEOUT)?))
}

fn push_plan(system: &dyn System, root: &Path, target: RemoteBranch) -> Result<PushPlan, String> {
    let server_hash = server_hash(system, root, &target);
    let (commits, ahead, behind) = match &server_hash {
        Some(hash) => {
            let (ahead, behind) = distance(system, root, hash)?;
            let range = format!("{hash}..HEAD");

            (last_commits(system, root, &[&range])?, ahead, behind)
        }
        None => {
            let known = format!("--remotes={}", target.remote);
            let range = ["HEAD", "--not", &known];
            let arguments = [&["rev-list", "--count"], &range[..], &["--"]].concat();
            let count = system.git(root, &arguments, LOCAL_TIMEOUT)?;
            let ahead = count.trim().parse().unwrap_or(0);

            (last_commits(system, root, &range)?, ahead, 0)
        }
    };

    Ok(PushPlan {
        target,
        server_hash,
        commits,
        ahead,
        behind,
    })
}

/// Первая строка сообщений git, которая называет причину.
fn reason(log: &str) -> String {
    let is_reason = |line: &&str| line.starts_with("error:") || line.starts_with("fatal:");
    let line = log.lines().find(is_reason).or_else(|| log.lines().last());
    let line = line.unwrap_or_default();

    (line.split_once(": "))
        .filter(|_| is_reason(&line))
        .map_or(line, |(_, reason)| reason)
        .to_owned()
}

impl Vcs {
    /// Можно ли сейчас менять ветку: правок в открытых текстах нет, слияние не начато. Если нельзя,
    /// говорит об этом. Пока идёт переключение, тоже нельзя, но его видно и так. У запроса на
    /// слияние ветки не меняются.
    pub(super) fn is_ready_for_files_change(&self, cx: &mut Cx<Self>) -> bool {
        if self.branch_switch.is_some() || self.review().is_some() {
            return false;
        }
        if crate::registry::edited(&cx.views()).next().is_some() {
            let save = cx.style().keys.get(KeyAction::FileSave);
            let refusal = Phrase::SaveBeforeBranch(shown(save)).to_string();
            cx.send(StatusMsg::Show(refusal));

            return false;
        }
        if self.local_branches.operation.is_some() {
            cx.send(StatusMsg::Show(t(UiText::FinishOperation).into()));

            return false;
        }

        true
    }

    /// Имя открытой ветки; если открыт отдельный коммит, говорит об этом.
    fn current_branch(&self, cx: &mut Cx<Self>) -> Option<String> {
        if !self.local_branches.has_repo() {
            cx.refuse(UiText::NoRepository);

            return None;
        }
        if self.review().is_some() {
            return None;
        }
        let branch = self.local_branches.current_branch.clone();
        if branch.is_empty() {
            cx.send(StatusMsg::Show(t(UiText::NoCurrentBranch).into()));

            return None;
        }

        Some(branch)
    }

    /// Делает `action` с удалённым репозиторием текущей ветки, а если неизвестно, какой из них её, -
    /// сначала спрашивает.
    pub(super) fn start_remote_action(&mut self, action: RemoteAction, cx: &mut Cx<Self>) {
        let branch = &self.local_branches.current_branch;
        let remotes = &self.local_branches.remotes;
        // Без открытой ветки отправлять и обновлять нечего: об этом скажет само действие.
        let has_branch = action == RemoteAction::Fetch || !branch.is_empty();
        let anchor = (remotes.is_choice_needed(branch) && has_branch && self.review().is_none())
            .then(|| title_anchor(&cx.views(), 1))
            .flatten();
        let Some(anchor) = anchor else {
            let remote = self.local_branches.remote().to_owned();

            return self.run_remote_action(action, remote, cx);
        };
        let names = remotes.names().to_vec();
        let item = |remote: &String| {
            let (text, icon) = match action {
                RemoteAction::Push => (Phrase::PushToRemote(shown(remote)), Icon::Send),
                RemoteAction::Update => (Phrase::UpdateFrom(shown(remote)), Icon::ArrowDown),
                RemoteAction::Fetch => (Phrase::FetchFrom(shown(remote)), Icon::Download),
            };

            Item {
                text: text.to_string(),
                icon: Some(ItemIcon::Action(icon)),
                ..Item::default()
            }
        };
        let request = MenuRequest {
            cause: None,
            anchor: Anchor::Point(Point {
                x: anchor.left.into(),
                y: anchor.top as f64,
            }),
            items: names.iter().map(item).collect(),
            two_line_rows: false,
            locations_header: None,
        };
        cx.ask::<Popup>(PopupRequest::Menu(request), REMOTE_MENU, move |reply| {
            VcsMsg::RemoteChosen(action, names.clone(), reply)
        });
    }

    pub(super) fn remote_chosen(
        &mut self,
        action: RemoteAction,
        remotes: &[String],
        reply: Reply<PopupAnswer>,
        cx: &mut Cx<Self>,
    ) {
        if let Reply::Answered(PopupAnswer::Item { item, .. }) = reply
            && let Some(remote) = remotes.get(item)
        {
            self.run_remote_action(action, remote.clone(), cx);
        }
    }

    fn run_remote_action(&mut self, action: RemoteAction, remote: String, cx: &mut Cx<Self>) {
        match action {
            RemoteAction::Push => self.plan_push(remote, cx),
            RemoteAction::Update => {
                if self.current_branch(cx).is_some() {
                    self.start_branch_change(BranchChange::Update(remote), cx);
                }
            }
            RemoteAction::Fetch => self.fetch(remote, cx),
        }
    }

    /// Спрашивает git, что уйдёт на сервер `remote`; ответ откроет окошко отправки.
    fn plan_push(&mut self, remote: String, cx: &mut Cx<Self>) {
        let Some(branch) = self.current_branch(cx) else {
            return;
        };
        let root = self.root.clone();
        let target = RemoteBranch::new(remote, branch);
        let query = Query::new(WorkQueue::Git, move |system| {
            push_plan(system, &root, target)
        });
        cx.query(query.in_slot(PUSH_PLAN), VcsMsg::PushPlanned);
    }

    pub(super) fn push_planned(
        &mut self,
        answer: Answer<Result<PushPlan, String>>,
        cx: &mut Cx<Self>,
    ) {
        let plan = match answer {
            Answer::Cached(Ok(plan)) | Answer::Fresh(Ok(plan)) => plan,
            Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) => {
                return cx.send(StatusMsg::Fail(error));
            }
            Answer::Failed => {
                return cx.send(StatusMsg::Fail(internal_error().into()));
            }
        };
        if plan.target.name != self.local_branches.current_branch {
            return;
        }
        if plan.server_hash.is_some() && plan.ahead == 0 {
            return cx.send(StatusMsg::Show(t(UiText::NothingToPush).into()));
        }
        let branch = &plan.target.name;
        let mut text = match plan.server_hash.is_some() {
            true => Phrase::PushTo {
                branch: shown(branch),
                upstream: shown(&plan.target),
            },
            false => Phrase::PushNew {
                branch: shown(branch),
                remote: shown(self.named_remote(&plan.target.remote)),
            },
        }
        .to_string();
        let mut options = vec![QuestionOption::new(t(UiText::Dismiss))];
        if plan.behind > 0 {
            let (ahead, behind) = (plan.ahead, plan.behind);
            text = format!("{text}. {}", Phrase::Diverged { ahead, behind });
            options.push(QuestionOption::new(t(UiText::MergeAndPush)));
            match is_protected(branch) {
                true => text = format!("{text}. {}", t(UiText::ProtectedNoReplace)),
                false => options.push(QuestionOption::danger(t(UiText::ReplaceOnServer))),
            }
        } else {
            options.push(QuestionOption::new(t(UiText::PushButton)));
        }
        let question = PopupQuestion {
            title: t(UiText::PushTitle).into(),
            text,
            rows: commit_rows(&plan.commits, plan.ahead),
            options,
            primary: ACCEPT,
            cancel: Some(CANCEL),
            ..PopupQuestion::default()
        };
        self.ask_remote(RemoteQuestion::Push(plan), question, cx);
    }

    /// Имя удалённого `remote` для сообщения; пусто, если он один и так ясно, о каком речь.
    pub(super) fn named_remote<'a>(&self, remote: &'a str) -> &'a str {
        match self.local_branches.remotes.names().len() {
            0 | 1 => "",
            _ => remote,
        }
    }

    pub(super) fn ask_remote(
        &self,
        subject: RemoteQuestion,
        question: PopupQuestion,
        cx: &mut Cx<Self>,
    ) {
        cx.ask::<Popup>(PopupRequest::Question(question), DIALOG, move |reply| {
            VcsMsg::RemoteAnswered(subject.clone(), reply)
        });
    }

    pub(super) fn remote_answered(
        &mut self,
        subject: RemoteQuestion,
        reply: Reply<PopupAnswer>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(PopupAnswer::Button { option, .. }) = reply else {
            return;
        };
        match (subject, option) {
            (RemoteQuestion::Push(plan), ACCEPT) if plan.behind > 0 => {
                self.start_server_merge(plan.target.remote, true, cx);
            }
            (RemoteQuestion::Push(plan), ACCEPT) => self.push(plan, false, cx),
            (RemoteQuestion::Push(plan), REPLACE) => self.push(plan, true, cx),
            (RemoteQuestion::Merge(remote), ACCEPT) => {
                self.start_server_merge(remote, false, cx);
            }
            (RemoteQuestion::Abort(operation), ACCEPT) => self.abort(operation, cx),
            (RemoteQuestion::FinishUpdate(update, action), option) => {
                self.finish_answered(*update, *action, option, cx);
            }
            _ => {}
        }
    }

    /// Отправляет ветку. `replaces` - заменить ею ветку на сервере, если та всё ещё такая, какой её
    /// видел пользователь.
    fn push(&mut self, plan: PushPlan, replaces: bool, cx: &mut Cx<Self>) {
        self.close_toasts(ToastTopic::Push, cx);
        let RemoteBranch { remote, name } = plan.target.clone();
        let reference = format!("refs/heads/{name}:refs/heads/{name}");
        let lease = (plan.server_hash.as_ref())
            .filter(|_| replaces && !is_protected(&name))
            .map(|hash| format!("--force-with-lease=refs/heads/{name}:{hash}"));
        let write = GitWrite::push(move |system, root, observer| {
            let mut arguments = vec!["push", "--progress", "-u"];
            arguments.extend(lease.as_deref());
            arguments.extend([&*remote, &reference]);

            system.git_for_user(root, &arguments, None, observer)
        });
        let write = write.shown_as(WorkIndicator::Pushing);
        self.enqueue(write, Purpose::Push(plan), cx);
    }

    pub(super) fn pushed(&mut self, plan: PushPlan, result: WriteResult, cx: &mut Cx<Self>) {
        let done = ToastTitle::Pushed {
            branch: plan.target.name.clone(),
            count: plan.ahead,
        };
        let log = match result {
            Ok(UserResult::Done { log, .. }) => {
                let Some(link) = new_request_link(&log) else {
                    return cx.send(StatusMsg::Done(done.to_string()));
                };
                let toast = ToastState {
                    actions: vec![ToastAction::OpenLink(link.to_owned())],
                    ..ToastState::done(ToastTopic::Push, done)
                };

                return self.show_toast(toast, cx);
            }
            Ok(UserResult::Stopped) => {
                return cx.send(StatusMsg::Show(t(UiText::OperationStopped).into()));
            }
            // Хук pre-push пишет в обычный вывод.
            Ok(UserResult::Refused { output, log }) => format!("{output}{log}"),
            Err(error) => error,
        };
        let refusal = refusal(&log);
        if refusal == RemoteRefusal::NewCommits {
            let toast = ToastState {
                icon: Icon::CloudOff,
                note: ToastNote::Text(plan.target.to_string()),
                actions: vec![
                    ToastAction::MergeAndPush(plan.target.remote.clone()),
                    ToastAction::ShowServerCommits(plan.target.remote),
                ],
                ..ToastState::failure(ToastTopic::Push, UiText::PushNewCommits)
            };

            return self.show_toast(toast, cx);
        }
        self.show_refusal(ToastTopic::Push, (UiText::PushFailed, refusal), log, cx);
    }

    /// Отказ сервера или git: короткое сообщение и ссылка на вывод целиком.
    pub(super) fn show_refusal(
        &mut self,
        topic: ToastTopic,
        (title, refusal): (UiText, RemoteRefusal),
        log: String,
        cx: &mut Cx<Self>,
    ) {
        let (reason_text, icon) = match refusal {
            RemoteRefusal::Declined => (Some(UiText::PushDeclined), Icon::Error),
            RemoteRefusal::NoAccess => (Some(UiText::NoServerAccess), Icon::Lock),
            RemoteRefusal::NoConnection => (Some(UiText::NoServerConnection), Icon::CloudOff),
            RemoteRefusal::NoServer => (Some(UiText::NoGitServer), Icon::CloudOff),
            RemoteRefusal::NewCommits | RemoteRefusal::Other => (None, Icon::Error),
        };
        let toast = ToastState {
            icon,
            note: match reason_text {
                Some(text) => ToastNote::Key(text),
                None => ToastNote::Text(reason(&log)),
            },
            actions: vec![ToastAction::ShowOutput { title, log }],
            ..ToastState::failure(topic, title)
        };
        self.show_toast(toast, cx);
    }

    /// "Обновить ветку": забирает ветки с сервера `remote` и перематывает текущую. Если она
    /// разошлась со своей парой, предлагает слить. Прервать можно только загрузку.
    pub(super) fn update_branch(&mut self, remote: String, cx: &mut Cx<Self>) {
        let Some(branch) = self.current_branch(cx) else {
            return;
        };
        self.close_toasts(ToastTopic::Update, cx);
        let not_found = Phrase::BranchNotOnServer(shown(self.named_remote(&remote))).to_string();
        let branch = RemoteBranch::new(remote, branch);
        let server_branch = branch.clone();
        let write = GitWrite::new(move |system, root, observer| {
            if server_hash(system, root, &server_branch).is_none() {
                return Err(not_found);
            }
            let pair = server_branch.to_string();
            let (ahead, behind) = distance(system, root, &pair)?;
            if ahead == 0 && behind > 0 {
                let merge = ["merge", "--ff-only", "-q", &pair];
                let merge_result = system.git_for_user(root, &merge, None, observer)?;
                if !matches!(merge_result, UserResult::Done { .. }) {
                    return Ok(merge_result);
                }
            }

            Ok(UserResult::Done {
                output: format!("{ahead} {behind}"),
                log: String::new(),
            })
        });
        let write = write
            .shown_as(WorkIndicator::Merging)
            .changing_files()
            .after_download(WorkIndicator::Fetching, fetch_of(branch.remote.clone()));
        self.enqueue(write, Purpose::Update(branch), cx);
    }

    pub(super) fn handle_update_result(
        &mut self,
        branch: RemoteBranch,
        result: WriteResult,
        cx: &mut Cx<Self>,
    ) {
        let counts = match result {
            Ok(UserResult::Done { output, .. }) => output,
            Ok(UserResult::Stopped) => {
                return cx.send(StatusMsg::Show(t(UiText::OperationStopped).into()));
            }
            Ok(UserResult::Refused { log, .. }) => {
                let refusal = (UiText::BranchUpdateFailed, refusal(&log));

                return self.show_refusal(ToastTopic::Update, refusal, log, cx);
            }
            Err(error) => return cx.send(StatusMsg::Fail(error)),
        };
        let counts = counts.split_once(' ');
        let count = |text: &str| text.parse().unwrap_or(0);
        let (ahead, behind) =
            counts.map_or((0, 0), |(ahead, behind)| (count(ahead), count(behind)));
        match (ahead, behind) {
            (_, 0) => cx.send(StatusMsg::Show(t(UiText::NothingToUpdate).into())),
            (0, count) => {
                let branch = &branch.name;
                cx.send(StatusMsg::Done(
                    Phrase::Updated {
                        branch: shown(branch),
                        count,
                    }
                    .to_string(),
                ));
            }
            (ahead, behind) => {
                let question = PopupQuestion {
                    title: t(UiText::DivergedTitle).into(),
                    name: branch.name,
                    text: Phrase::Diverged { ahead, behind }.to_string(),
                    options: vec![
                        QuestionOption::new(t(UiText::Dismiss)),
                        QuestionOption::new(t(UiText::MergeFromServer)),
                    ],
                    primary: ACCEPT,
                    cancel: Some(CANCEL),
                    ..PopupQuestion::default()
                };
                self.ask_remote(RemoteQuestion::Merge(branch.remote), question, cx);
            }
        }
    }

    pub(super) fn start_server_merge(
        &mut self,
        remote: String,
        then_push: bool,
        cx: &mut Cx<Self>,
    ) {
        if self.current_branch(cx).is_some() {
            self.start_branch_change(BranchChange::MergeServer { remote, then_push }, cx);
        }
    }

    /// Сливает в ветку её пару с сервера `remote`, а с `then_push` затем отправляет.
    pub(super) fn merge_server(&mut self, remote: String, then_push: bool, cx: &mut Cx<Self>) {
        let Some(branch) = self.current_branch(cx) else {
            return;
        };
        self.close_toasts(ToastTopic::Push, cx);
        self.close_toasts(ToastTopic::Merge, cx);
        let then_push_to = then_push.then(|| remote.clone());
        // На сервере могло появиться новое с тех пор, как ветку забирали.
        let fetch = fetch_of(remote.clone());
        let pair = RemoteBranch::new(remote, branch);
        let write = GitWrite::new(move |system, root, _| merge(system, root, &pair.to_string()));
        let write = write
            .shown_as(WorkIndicator::Merging)
            .changing_files()
            .after_download(WorkIndicator::Fetching, fetch);
        self.enqueue(write, Purpose::MergeServer { then_push_to }, cx);
    }

    pub(super) fn server_merged(
        &mut self,
        then_push_to: Option<String>,
        result: WriteResult,
        cx: &mut Cx<Self>,
    ) {
        if matches!(result, Ok(UserResult::Done { .. }))
            && let Some(remote) = then_push_to
        {
            return self.plan_push(remote, cx);
        }
        self.handle_merge_result((Operation::Merge, true), result, cx);
    }

    /// Повторяет коммит `hash` в текущей ветке или отменяет его новым коммитом.
    pub(super) fn apply_commit(&mut self, operation: Operation, hash: String, cx: &mut Cx<Self>) {
        self.close_toasts(ToastTopic::Merge, cx);
        let write = GitWrite::new(move |system, root, observer| {
            let arguments = match operation {
                Operation::Revert => ["revert", "--no-edit", &hash],
                _ => ["cherry-pick", "--allow-empty", &hash],
            };
            let result = system.git_for_user(root, &arguments, None, observer)?;
            let result = with_conflicts(system, root, result);
            // Повторять нечего: git ждёт, что делать с пустым коммитом, а в ветке уже всё есть.
            let is_empty = matches!(&result, UserResult::Refused { output, log }
                if output.is_empty() && !log.contains("error: "));
            if is_empty {
                let skip = [arguments[0], "--skip"];
                system.git_for_user(root, &skip, None, observer)?;

                return Err(t(UiText::NothingToApply).to_owned());
            }

            Ok(result)
        });
        let write = write.shown_as(WorkIndicator::Merging).changing_files();
        self.enqueue(write, Purpose::Apply(operation), cx);
    }

    /// Слияние кончилось: удалось, остановилось на конфликте или не началось. При `asks_server`
    /// перед ним забирали ветку, и отказать мог сервер.
    pub(super) fn handle_merge_result(
        &mut self,
        (operation, asks_server): (Operation, bool),
        result: WriteResult,
        cx: &mut Cx<Self>,
    ) {
        let (done_title, failed_title) = match operation {
            Operation::Merge | Operation::Rebase | Operation::Am => {
                (UiText::MergeDone, UiText::MergeFailed)
            }
            Operation::CherryPick => (UiText::PickDone, UiText::PickFailed),
            Operation::Revert => (UiText::RevertDone, UiText::RevertFailed),
        };
        let log = match result {
            Ok(UserResult::Done { .. }) => {
                return cx.send(StatusMsg::Done(t(done_title).into()));
            }
            Ok(UserResult::Stopped) => {
                return cx.send(StatusMsg::Show(t(UiText::OperationStopped).into()));
            }
            Ok(UserResult::Refused { output, .. }) if !output.is_empty() => {
                let conflicts: Vec<String> =
                    output.split_terminator('\0').map(str::to_owned).collect();
                let toast = ToastState {
                    note: ToastNote::Text(conflicts.join(", ")),
                    actions: vec![
                        ToastAction::ResolveConflicts(conflicts.clone()),
                        ToastAction::Abort(operation),
                    ],
                    title: match operation {
                        Operation::Merge | Operation::Rebase | Operation::Am => {
                            ToastTitle::MergeStopped(conflicts.len())
                        }
                        Operation::CherryPick => ToastTitle::PickStopped(conflicts.len()),
                        Operation::Revert => ToastTitle::RevertStopped(conflicts.len()),
                    },
                    ..ToastState::failure(ToastTopic::Merge, failed_title)
                };

                return self.show_toast(toast, cx);
            }
            Ok(UserResult::Refused { log, .. }) => log,
            Err(error) => error,
        };
        let refusal = match asks_server {
            true => refusal(&log),
            false => RemoteRefusal::Other,
        };
        self.show_refusal(ToastTopic::Merge, (failed_title, refusal), log, cx);
    }

    /// Показывает коммиты сервера `remote`, которых нет в ветке. Сначала забирает её: ссылку меняет
    /// и отправка, поэтому это запись в общей очереди.
    pub(super) fn ask_server_commits(&mut self, remote: String, cx: &mut Cx<Self>) {
        let Some(branch) = self.current_branch(cx) else {
            return;
        };
        let pair = RemoteBranch::new(remote, branch);
        let fetched = pair.clone();
        let write = GitWrite::stoppable(move |system, root, observer| {
            let refspec = fetched.refspec();
            let fetch = [
                "fetch",
                "--progress",
                "--no-tags",
                &fetched.remote,
                &refspec,
            ];

            system.git_for_user(root, &fetch, None, observer)
        });
        let write = write.shown_as(WorkIndicator::Fetching);
        self.enqueue(write, Purpose::ShowServerCommits(pair), cx);
    }

    /// Ветку забрали или связи нет: тогда остаются коммиты, известные с прошлого раза.
    pub(super) fn read_server_commits(
        &mut self,
        pair: RemoteBranch,
        result: &WriteResult,
        cx: &mut Cx<Self>,
    ) {
        if let Err(error) | Ok(UserResult::Refused { log: error, .. }) = result {
            log!("ветка {pair} не загружена: {error}");
        }
        let root = self.root.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            let (_, behind) = distance(system, &root, &pair.to_string())?;
            let range = format!("HEAD..{pair}");

            Ok((last_commits(system, &root, &[&range])?, behind))
        });
        let query = query
            .indicator(WorkIndicator::Fetching)
            .in_slot(SERVER_COMMITS);
        cx.query(query, VcsMsg::ServerCommits);
    }

    pub(super) fn server_commits_received(
        &mut self,
        answer: Answer<Result<(Vec<Commit>, usize), String>>,
        cx: &mut Cx<Self>,
    ) {
        let (commits, count) = match answer {
            Answer::Cached(Ok(commits)) | Answer::Fresh(Ok(commits)) => commits,
            Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) => {
                return cx.send(StatusMsg::Fail(error));
            }
            Answer::Failed => return cx.send(StatusMsg::Fail(internal_error().into())),
        };
        self.ask_local_branches(cx);
        let question = PopupQuestion {
            title: t(UiText::ServerCommitsTitle).into(),
            rows: commit_rows(&commits, count),
            options: vec![QuestionOption::new(t(UiText::CloseItem))],
            cancel: Some(CANCEL),
            ..PopupQuestion::default()
        };
        self.ask_remote(RemoteQuestion::ServerCommits, question, cx);
    }

    /// Спрашивает, прервать ли начатое слияние или другое действие: решённые конфликты пропадут.
    pub(super) fn ask_abort(&mut self, cx: &mut Cx<Self>) {
        let Some(operation) = self.local_branches.operation else {
            return;
        };
        let question = PopupQuestion {
            title: t(UiText::AbortTitle).into(),
            text: t(UiText::AbortNote).into(),
            options: vec![
                QuestionOption::new(t(UiText::Dismiss)),
                QuestionOption::danger(t(abort_label(operation))),
            ],
            primary: CANCEL,
            cancel: Some(CANCEL),
            warning: true,
            ..PopupQuestion::default()
        };
        self.ask_remote(RemoteQuestion::Abort(operation), question, cx);
    }

    /// Прерывает `operation`, если за время вопроса её не сменила другая.
    fn abort(&mut self, operation: Operation, cx: &mut Cx<Self>) {
        if self.local_branches.operation != Some(operation) {
            return;
        }
        let Some(git_dir) = self.local_branches.git_dirs.first().cloned() else {
            return;
        };
        self.close_toasts(ToastTopic::Merge, cx);
        let toplevel = self.local_branches.toplevel.clone();
        let write = GitWrite::new(move |system, root, observer| {
            let point = system.make_point(&toplevel, &git_dir, t(UiText::BeforeAbort), observer)?;
            if point.is_none() {
                return Ok(UserResult::Stopped);
            }

            system.git_for_user(root, &operation.abort_command(), None, observer)
        });
        let write = write.changing_files();
        self.enqueue(write, Purpose::Abort, cx);
    }

    pub(super) fn aborted(&mut self, result: WriteResult, cx: &mut Cx<Self>) {
        let log = match result {
            Ok(UserResult::Done { .. }) => {
                return cx.send(StatusMsg::Done(t(UiText::OperationAborted).into()));
            }
            Ok(UserResult::Stopped) => {
                return cx.send(StatusMsg::Show(t(UiText::OperationStopped).into()));
            }
            Ok(UserResult::Refused { log, .. }) => log,
            Err(error) => error,
        };
        let refusal = (UiText::AbortFailed, RemoteRefusal::Other);
        self.show_refusal(ToastTopic::Merge, refusal, log, cx);
    }
}

/// Загрузка веток удалённого `remote`: рабочей копии и своих веток она не меняет.
fn fetch_of(
    remote: String,
) -> impl FnOnce(&dyn System, &Path, &Observer) -> WriteResult + Send + 'static {
    move |system, root, observer| {
        system.git_for_user(root, &["fetch", "--progress", &remote], None, observer)
    }
}

/// Сливает `source` в текущую ветку. Если слияние остановил конфликт, вывод отказа - имена файлов с
/// конфликтами через нулевой байт.
pub(super) fn merge(system: &dyn System, root: &Path, source: &str) -> WriteResult {
    let arguments = ["merge", "--no-edit", source];
    let merge_result = system.git_for_user(root, &arguments, None, &Observer::NONE)?;

    Ok(with_conflicts(system, root, merge_result))
}

/// Подставляет в отказ `result` имена файлов с конфликтами.
pub(super) fn with_conflicts(system: &dyn System, root: &Path, result: UserResult) -> UserResult {
    let UserResult::Refused { log, output } = result else {
        return result;
    };
    let arguments = ["diff", "--name-only", "--diff-filter=U", "-z"];
    let names = system.git(root, &arguments, LOCAL_TIMEOUT);

    UserResult::Refused {
        output: names.unwrap_or_else(|error| {
            log!("файлы с конфликтами неизвестны: {error}");

            String::new()
        }),
        // О конфликте git пишет в обычный вывод.
        log: match log.trim().is_empty() {
            true => output,
            false => log,
        },
    }
}

/// Строки окошка о коммитах; если их больше, чем перечислено, последняя говорит, сколько ещё.
fn commit_rows(commits: &[Commit], count: usize) -> Vec<QuestionRow> {
    let remaining_count = count.saturating_sub(commits.len());
    let row = |commit: &Commit| QuestionRow {
        icon: Some(Icon::Commit),
        name: commit.subject.clone(),
        detail: commit.author.clone(),
        aside: QuestionAside::Text(commit.short_hash.clone()),
    };
    let more_row = QuestionRow {
        icon: Some(Icon::Commit),
        name: Phrase::MoreCommits(remaining_count).to_string(),
        detail: String::new(),
        aside: QuestionAside::Text(String::new()),
    };

    (commits.iter().map(row))
        .chain((remaining_count > 0).then_some(more_row))
        .collect()
}
