//! Действия с ветками: меню ветки, переключение вместе с правками или без них, создание,
//! переименование, удаление, слияние в текущую.

use std::{path::Path, time::Instant};

use pepe_lib::{
    infra::{failure::Failure, process::LOCAL_TIMEOUT},
    vcs::{
        args::GitArgs,
        commands,
        git::is_silent_refusal,
        queries,
        remote::refusal,
        remotes::RemoteBranch,
        repository::{CurrentBranch, Operation, is_protected},
        status::StatusEntry,
    },
};
use pepe_ui::{
    draw::Icon,
    git_status::GitStatus,
    keys::KeyAction,
    text::{Phrase, UiText, Wording, shown, t},
};

use super::{
    Vcs,
    branches::Branches,
    msg::{
        BranchBase, BranchChange, BranchMenuItem, BranchQuestion, BranchRemains, GitWrite,
        ListedBranch, VcsMsg, WriteResult,
    },
    offers::refused,
    remote::{MergeSource, merge},
    writes::Purpose,
};
use crate::{
    diffs::msg::{CompareRequest, ComparedSource, DiffsMsg, StartAt},
    exec::{
        Cx, Reply,
        view::Point,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    popup::{
        Popup,
        msg::{
            Anchor, Item, ItemIcon, MenuRequest, PopupAnswer, PopupQuestion, PopupRequest,
            QuestionAside, QuestionOption, QuestionRow,
        },
    },
    system::{Observer, System, UserResult},
};

pub(super) const BRANCH_MENU: RequestSlot = RequestSlot::new("branch-menu");
pub(super) const BRANCH_QUESTION: RequestSlot = RequestSlot::new("branch-question");
pub(super) const COMPARED: RequestSlot = RequestSlot::new("compared branch");
pub(super) const DELETE_CHECK: RequestSlot = RequestSlot::new("branch-delete-check");

/// Варианты окошка о правках.
const CARRY: usize = 2;
const LEAVE: usize = 1;

/// Переключение на ветку `name`: с выбора ветки до ответа git о том, какая открыта. Пока оно идёт,
/// другую ветку и запрос на слияние не выбрать.
pub(super) struct BranchSwitch {
    pub(super) name: String,
    pub(super) started_at: Instant,
    /// Команды кончились, а git ещё не ответил, какая ветка открыта.
    is_finished: bool,
}

impl BranchSwitch {
    pub(super) fn new(name: String, started_at: Instant) -> Self {
        BranchSwitch {
            name,
            started_at,
            is_finished: false,
        }
    }
}

fn done() -> UserResult {
    UserResult::Done {
        output: String::new(),
        log: String::new(),
    }
}

/// Загрузка одной ветки сервера командой `fetch`: рабочей копии и своих веток она не меняет.
fn fetch_branch(
    fetch: GitArgs,
) -> impl FnOnce(&dyn System, &Path, &Observer) -> WriteResult + Send + 'static {
    move |system, root, observer| system.git_for_user(root, &fetch, observer)
}

/// Подпись, под которой правки ветки ждут в `git stash`.
fn stash_message(branch: &str) -> String {
    format!("pepe: {branch}")
}

/// Имя записи `git stash` с правками ветки `branch`, самой новой.
fn stashed_edits(system: &dyn System, root: &Path, branch: &str) -> Option<String> {
    all_stashed_edits(system, root, branch).into_iter().next()
}

/// Имена записей `git stash` с правками ветки `branch`, новые первыми. Прежние версии git называют в
/// их заголовке только последнюю часть имени ветки.
fn all_stashed_edits(system: &dyn System, root: &Path, branch: &str) -> Vec<String> {
    let stashes = system.ask_git(root, &queries::stashes(), LOCAL_TIMEOUT);
    let message = stash_message(branch);
    let last_part = branch.rsplit('/').next().unwrap_or(branch);
    let titles = [branch, last_part].map(|name| format!("On {name}: {message}"));

    (stashes.unwrap_or_default().into_iter())
        .filter(|(_, title)| titles.contains(title))
        .map(|(name, _)| name)
        .collect()
}

/// Переписывает под заголовок `title` все правки, которые ждут ветку `branch`. Ошибка - имя записи,
/// которая осталась под прежним.
fn retitle_edits(
    system: &dyn System,
    root: &Path,
    observer: &Observer,
    (branch, title): (&str, &str),
) -> Result<(), String> {
    let run = |command: &GitArgs| match system.git_for_user(root, command, observer) {
        Ok(UserResult::Done { output, .. }) => Some(output),
        Ok(UserResult::Refused { .. } | UserResult::Stopped) | Err(_) => None,
    };
    let retitle = |stash: &str| {
        let parents = system.ask_git(root, &queries::parents(stash), LOCAL_TIMEOUT);
        // Коммит новый: о прежнем, если он и так верхний, `git stash store` ничего не записал бы.
        let commit = run(&commands::copy_stash(stash, &parents.ok()?, title))?;
        run(&commands::store_stash(commit.trim(), title))?;
        // Номера записей сдвинулись. Прежняя убирается последней: правки всегда где-то лежат.
        let old_stash = all_stashed_edits(system, root, branch).pop()?;

        run(&commands::drop_stash(&old_stash))
    };
    for _ in all_stashed_edits(system, root, branch) {
        // Сначала старые: порядок записей остаётся прежним.
        if let Some(stash) = all_stashed_edits(system, root, branch).pop() {
            retitle(&stash).ok_or(stash)?;
        }
    }

    Ok(())
}

/// Чем кончилось переключение для правок ветки, на которую вернулись.
const EDITS_BACK: &str = "back";
/// Начало итога, за которым стоит имя записи `git stash`.
const EDITS_WAIT: &str = "wait ";

/// Переключает проект на ветку `name`. С `leaves_edits` правки остаются на прежней ветке `from`, а
/// оставленные раньше на новой возвращаются.
fn switch(
    system: &dyn System,
    root: &Path,
    observer: &Observer,
    (from, name, remote): (&str, &str, Option<&str>),
    leaves_edits: bool,
) -> WriteResult {
    let run = |command: &GitArgs| system.git_for_user(root, command, observer);
    if leaves_edits {
        let stashed = run(&commands::stash(&stash_message(from)))?;
        if !matches!(stashed, UserResult::Done { .. }) {
            return Ok(stashed);
        }
    }
    if let Err(error) = system.checkout(root, name, remote) {
        let refused = Ok(UserResult::refused(String::new(), error.raw_text()));
        let Some(stash) = (leaves_edits.then(|| stashed_edits(system, root, from))).flatten()
        else {
            return refused;
        };
        // Ветка прежняя - её правки возвращаются на место. Но git отказывает и тогда, когда ветку уже
        // сменил (хук post-checkout): правки прежней ветки на новую не ложатся.
        let current = system.ask_git(root, &queries::current_branch(), LOCAL_TIMEOUT);
        let is_same_branch =
            (current.ok().and_then(CurrentBranch::name)).is_some_and(|current| current == from);
        let is_returned = is_same_branch
            && matches!(
                run(&commands::return_stash(Some(&stash))),
                Ok(UserResult::Done { .. })
            );

        return match is_returned {
            true => refused,
            false => {
                let words = Wording::from(UiText::EditsNotReturned)
                    .because(Phrase::EditsInStash(shown(stash)));

                Err(Failure::new(words, error.raw_text()))
            }
        };
    }
    let Some(stash) = stashed_edits(system, root, name) else {
        return Ok(done());
    };
    let pop_result = run(&commands::return_stash(Some(&stash)))?;
    let outcome = match pop_result {
        UserResult::Done { .. } => EDITS_BACK.to_owned(),
        UserResult::Refused { .. } | UserResult::Stopped => format!("{EDITS_WAIT}{stash}"),
    };

    Ok(UserResult::Done {
        output: outcome,
        log: String::new(),
    })
}

/// Говорит, что правки ветки не вернутся сами и ждут в записи `stash`.
fn tell_waiting_edits(stash: &str, cx: &mut Cx<Vcs>) {
    let place = Phrase::EditsInStash(shown(stash));
    let text = Wording::from(UiText::EditsNotReturned).because(place);
    cx.tell_failure(UiText::WorkSwitching, text);
}

impl Vcs {
    /// Показывает в заголовке, что идёт переключение на ветку `name`.
    fn start_branch_switch(&mut self, name: String, cx: &mut Cx<Self>) {
        self.branch_switch = Some(BranchSwitch::new(name, cx.now));
        self.publish_heading(cx);
    }

    /// Команды переключения кончились: заголовок ждёт ответа git о ветках.
    pub(super) fn finish_branch_switch(&mut self) {
        if let Some(branch_switch) = &mut self.branch_switch {
            branch_switch.is_finished = true;
        }
    }

    /// Git ответил о ветках: кончившееся переключение больше не показывается.
    pub(super) fn forget_finished_switch(&mut self) {
        self.branch_switch.take_if(|it| it.is_finished);
    }

    /// После сброса ждущие записи пропали, а о ветках, может быть, некому ответить.
    pub(super) fn restore_branch_switch(&mut self, cx: &mut Cx<Self>) {
        self.branch_switch = self.running_switch();
        self.publish_heading(cx);
        self.ask_local_branches(cx);
    }

    /// Изменённые и новые файлы рабочей копии.
    fn changed_files(&self) -> impl Iterator<Item = &StatusEntry> {
        let entries = self.repository.get(&()).map(|it| &it.entries);
        let entries = entries.into_iter().flat_map(|entries| entries.iter());

        entries.filter(|entry| entry.status() != GitStatus::Ignored)
    }

    pub(super) fn changed_file_count(&self) -> usize {
        self.changed_files().count()
    }

    /// Просят переключиться на ветку `name`; на открытую переключаться незачем.
    pub(super) fn start_switch(&mut self, name: String, remote: Option<String>, cx: &mut Cx<Self>) {
        if name != self.local_branches.current_branch {
            self.start_branch_change(BranchChange::Switch { name, remote }, cx);
        }
    }

    /// Переключает на ветку `name`, а с `remote` сначала забирает её оттуда. Если в рабочей копии
    /// есть правки, спрашивает, что с ними делать.
    pub(super) fn request_switch(
        &mut self,
        name: String,
        remote: Option<String>,
        cx: &mut Cx<Self>,
    ) {
        let current = &self.local_branches.current_branch;
        let count = self.changed_file_count();
        if count == 0 {
            return self.switch(name, remote, false, cx);
        }
        let row = |entry: &StatusEntry| {
            let (dir, name) = entry.path.shown_parts();

            QuestionRow {
                icon: None,
                name: name.into_text(),
                detail: dir.into_text(),
                aside: QuestionAside::Text(
                    pepe_ui::draw::parts::status_letter(entry.status()).into(),
                ),
            }
        };
        let mut options = vec![
            QuestionOption::new(t(UiText::Dismiss)),
            QuestionOption::new(t(UiText::LeaveOnBranch)),
            QuestionOption::new(t(UiText::CarryEdits)),
        ];
        // У отдельного коммита нет имени, под которым правки ждали бы возвращения.
        let has_name = !current.is_empty();
        if !has_name {
            options.remove(LEAVE);
        }
        let question = PopupQuestion {
            title: Phrase::SwitchTitle(shown(&name)).to_string(),
            name: current.clone(),
            text: Phrase::UncommittedFiles(count).to_string(),
            rows: self.changed_files().map(row).collect(),
            primary: options.len() - 1,
            options,
            cancel: Some(0),
            warning: true,
            ..PopupQuestion::default()
        };
        let subject = BranchQuestion::Switch {
            name,
            remote,
            has_leave: has_name,
        };
        self.ask_about_branch(subject, question, cx);
    }

    fn ask_about_branch(
        &self,
        subject: BranchQuestion,
        question: PopupQuestion,
        cx: &mut Cx<Self>,
    ) {
        cx.ask::<Popup>(
            PopupRequest::Question(question),
            BRANCH_QUESTION,
            move |reply| VcsMsg::BranchAnswered(subject.clone(), reply),
        );
    }

    pub(super) fn branch_answered(
        &mut self,
        subject: BranchQuestion,
        reply: Reply<PopupAnswer>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(PopupAnswer::Button { option, .. }) = reply else {
            return;
        };
        match subject {
            BranchQuestion::Switch {
                name,
                remote,
                has_leave,
            } => match option {
                0 => {}
                LEAVE if has_leave => self.switch(name, remote, true, cx),
                CARRY | LEAVE => self.switch(name, remote, false, cx),
                _ => {}
            },
            BranchQuestion::Delete { name, count, hash } if option == 1 => {
                self.delete_branch(name, (count, hash), cx);
            }
            BranchQuestion::Delete { .. } => {}
        }
    }

    fn switch(
        &mut self,
        name: String,
        remote: Option<String>,
        leaves_edits: bool,
        cx: &mut Cx<Self>,
    ) {
        if self.review().is_some() {
            return;
        }
        if !pepe_lib::vcs::git::is_branch(&name) {
            return cx.tell(UiText::WorkSwitching, Phrase::BadBranchName(shown(name)));
        }
        self.withdraw(UiText::WorkSwitching, cx);
        let (from, to) = (self.local_branches.current_branch.clone(), name.clone());
        let fetched_from = remote.clone();
        let write = GitWrite::new(move |system, root, observer| {
            let branches = (&*from, &*to, remote.as_deref());

            switch(system, root, observer, branches, leaves_edits)
        });
        let mut write = write.shown_as(UiText::WorkSwitching).changing_files();
        if let Some(remote) = fetched_from {
            let fetch = commands::fetch_branch(&RemoteBranch::new(remote, name.clone()), false);
            write = write.after_download(UiText::WorkFetching, fetch_branch(fetch));
        }
        self.start_branch_switch(name.clone(), cx);
        self.enqueue(write, Purpose::Switch(name), cx);
    }

    /// Переход на ветку кончился, успешно или нет.
    pub(super) fn handle_switch_result(
        &mut self,
        name: &str,
        result: WriteResult,
        cx: &mut Cx<Self>,
    ) {
        let Some(outcome) = self.branch_changed(UiText::SwitchFailed, result, cx) else {
            return;
        };
        match (&*outcome, outcome.strip_prefix(EDITS_WAIT)) {
            (EDITS_BACK, _) => {
                cx.tell_done(UiText::WorkSwitching, Phrase::BranchWithEdits(shown(name)));
            }
            (_, Some(stash)) => tell_waiting_edits(stash, cx),
            _ => cx.tell_done(UiText::WorkSwitching, Phrase::BranchIs(shown(name))),
        }
    }

    /// Вывод удавшегося действия с веткой; об отказе говорит сообщение со словами `title`.
    fn branch_changed(
        &mut self,
        title: UiText,
        result: WriteResult,
        cx: &mut Cx<Self>,
    ) -> Option<String> {
        let failure = match result {
            Ok(UserResult::Done { output, .. }) => return Some(output),
            Ok(UserResult::Stopped) => {
                cx.tell(UiText::WorkSwitching, UiText::OperationStopped);

                return None;
            }
            Ok(UserResult::Refused { log, .. }) => Failure::new(title, log),
            Err(error) => error.of(title),
        };
        self.tell_refusal(UiText::WorkSwitching, failure, cx);

        None
    }

    /// Просят завести ветку `name` от `base`. Рабочую копию меняет только переход на другой коммит.
    pub(super) fn start_creation(
        &mut self,
        name: String,
        base: BranchBase,
        switches: bool,
        cx: &mut Cx<Self>,
    ) {
        match switches && base != BranchBase::Current {
            true => self.start_branch_change(BranchChange::Create { name, base }, cx),
            false => self.create_branch(name, base, switches, cx),
        }
    }

    /// Заводит ветку `name` от `base` и, если `switches`, переключает на неё. Правки рабочей копии
    /// остаются.
    pub(super) fn create_branch(
        &mut self,
        name: String,
        base: BranchBase,
        switches: bool,
        cx: &mut Cx<Self>,
    ) {
        let changes_files = switches && base != BranchBase::Current;
        if self.review().is_some() {
            return;
        }
        self.withdraw(UiText::WorkSwitching, cx);
        let (start, fetched_branch) = match base {
            BranchBase::Current => ("HEAD".to_owned(), None),
            BranchBase::Local(branch) => (format!("refs/heads/{branch}"), None),
            BranchBase::Main(branch) | BranchBase::Remote(branch) => {
                (branch.reference(), Some(branch))
            }
        };
        let create = commands::create_branch(&name, &start, switches);
        let write = GitWrite::new(move |system, root, observer| {
            system.git_for_user(root, &create, observer)
        });
        let mut write = write.shown_as(UiText::WorkSwitching);
        if changes_files {
            write = write.changing_files();
        }
        if let Some(branch) = fetched_branch {
            write = write.after_download(
                UiText::WorkFetching,
                fetch_branch(commands::fetch_branch(&branch, true)),
            );
        }
        if switches {
            self.start_branch_switch(name.clone(), cx);
        }
        self.enqueue(write, Purpose::Create { name, switches }, cx);
    }

    pub(super) fn handle_creation_result(
        &mut self,
        name: &str,
        result: WriteResult,
        cx: &mut Cx<Self>,
    ) {
        if (self.branch_changed(UiText::BranchFailed, result, cx)).is_some() {
            cx.tell_done(UiText::WorkSwitching, Phrase::BranchIs(shown(name)));
        }
    }

    pub(super) fn rename_branch(&mut self, old_name: String, name: String, cx: &mut Cx<Self>) {
        self.withdraw(UiText::WorkSwitching, cx);
        let rename = commands::rename_branch(&old_name, &name);
        let new_name = name.clone();
        let write = GitWrite::new(move |system, root, observer| {
            let result = system.git_for_user(root, &rename, observer)?;
            if !matches!(result, UserResult::Done { .. }) {
                return Ok(result);
            }
            // Оставленные на ветке правки ищутся по её имени.
            let title = format!("On {new_name}: {}", stash_message(&new_name));
            let moved = retitle_edits(system, root, observer, (&old_name, &title));

            Ok(moved.map_or_else(
                |stash| UserResult::Done {
                    output: format!("{EDITS_WAIT}{stash}"),
                    log: String::new(),
                },
                |()| done(),
            ))
        });
        self.enqueue(write, Purpose::Rename(name), cx);
    }

    pub(super) fn renamed(&mut self, name: &str, result: WriteResult, cx: &mut Cx<Self>) {
        let Some(outcome) = self.branch_changed(UiText::RenameFailed, result, cx) else {
            return;
        };
        match outcome.strip_prefix(EDITS_WAIT) {
            Some(stash) => tell_waiting_edits(stash, cx),
            None => cx.tell_done(UiText::WorkSwitching, Phrase::BranchIs(shown(name))),
        }
    }

    /// Узнаёт, что потеряется вместе с веткой `name`: коммиты, которых нет ни в одной другой, и
    /// правки, которые её ждут.
    fn check_deletion(&mut self, name: String, cx: &mut Cx<Self>) {
        let root = self.root.clone();
        let checked_name = name.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            let count = queries::unique_count(&checked_name);
            let count = system.ask_git(&root, &count, LOCAL_TIMEOUT)?;
            let hash = queries::short_commit(&format!("refs/heads/{checked_name}"));
            let hash = system.ask_git(&root, &hash, LOCAL_TIMEOUT)?;
            let has_edits = stashed_edits(system, &root, &checked_name).is_some();

            Ok(BranchRemains {
                count,
                hash,
                has_edits,
            })
        });
        cx.query(query.in_slot(DELETE_CHECK), move |answer| {
            VcsMsg::DeletionChecked(name.clone(), answer)
        });
    }

    pub(super) fn deletion_checked(
        &mut self,
        name: String,
        answer: Answer<Result<BranchRemains, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let BranchRemains {
            count,
            hash,
            has_edits,
        } = match answer {
            Answer::Cached(Ok(remains)) | Answer::Fresh(Ok(remains)) => remains,
            Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) => {
                return cx.tell_failure(UiText::WorkSwitching, error.of(UiText::DeleteFailed));
            }
            Answer::Failed => return cx.tell_failure(UiText::WorkSwitching, UiText::InternalError),
        };
        if count == 0 && !has_edits {
            return self.delete_branch(name, (count, hash), cx);
        }
        let lost_commits = (count > 0).then(|| {
            let name = shown(&name);

            Phrase::OnlyHere { name, count }.to_string()
        });
        let waiting_edits = has_edits.then(|| Phrase::EditsOutliveBranch(shown(&name)).to_string());
        let text: Vec<String> = lost_commits.into_iter().chain(waiting_edits).collect();
        let question = PopupQuestion {
            title: t(UiText::DeleteBranchTitle).into(),
            text: text.join("\n"),
            options: vec![
                QuestionOption::new(t(UiText::Dismiss)),
                QuestionOption::danger(t(UiText::Delete)),
            ],
            primary: 0,
            cancel: Some(0),
            warning: true,
            ..PopupQuestion::default()
        };
        let deletion = BranchQuestion::Delete { name, count, hash };
        self.ask_about_branch(deletion, question, cx);
    }

    /// Удаляет ветку `name`, пока она стоит на коммите `hash`, а коммитов, которых нет в других, у
    /// неё не больше `count`.
    fn delete_branch(&mut self, name: String, (count, hash): (usize, String), cx: &mut Cx<Self>) {
        self.withdraw(UiText::WorkSwitching, cx);
        let (branch, expected) = (name.clone(), hash.clone());
        let write = GitWrite::new(move |system, root, observer| {
            // Пока окошко было открыто, на ветке могли появиться новые коммиты.
            let now = queries::short_commit(&format!("refs/heads/{branch}"));
            if system.ask_git(root, &now, LOCAL_TIMEOUT)? != expected {
                return Err(UiText::BranchMoved.into());
            }
            // Ветку с теми же коммитами могли удалить раньше, пока эта ждала очереди.
            let unique_count = queries::unique_count(&branch);
            if system.ask_git(root, &unique_count, LOCAL_TIMEOUT)? > count {
                return Err(UiText::BranchBecameTheOnlyOne.into());
            }

            // Без `-D` git сверялся бы с парой ветки, а она к этому времени проверена.
            let result = system.git_for_user(root, &commands::delete_branch(&branch), observer)?;
            if matches!(result, UserResult::Done { .. }) {
                // Иначе эти правки легли бы на новую ветку с тем же именем.
                let title = format!("On {branch}: pepe (deleted): {branch}");
                if let Err(stash) = retitle_edits(system, root, observer, (&branch, &title)) {
                    log!("правки удалённой ветки {branch} остались под прежним именем: {stash}");
                }
            }

            Ok(result)
        });
        self.enqueue(write, Purpose::Delete { name, hash }, cx);
    }

    pub(super) fn handle_deletion_result(
        &mut self,
        name: &str,
        hash: &str,
        result: WriteResult,
        cx: &mut Cx<Self>,
    ) {
        if (self.branch_changed(UiText::DeleteFailed, result, cx)).is_some() {
            let message = Phrase::BranchDeleted {
                name: shown(name),
                hash: shown(hash),
            };
            cx.tell_done(UiText::WorkSwitching, message);
        }
    }

    /// "Получить из ...": обновляет ветки сервера `remote`, не трогая рабочую копию.
    pub(super) fn fetch(&mut self, remote: String, cx: &mut Cx<Self>) {
        self.withdraw(UiText::WorkFetching, cx);
        let fetch = commands::fetch_with_deletions(&remote);
        let write = GitWrite::stoppable(move |system, root, observer| {
            system.git_for_user(root, &fetch, observer)
        });
        let write = write.shown_as(UiText::WorkFetching);
        self.enqueue(write, Purpose::Fetch(remote), cx);
    }

    pub(super) fn fetched(&mut self, remote: &str, result: WriteResult, cx: &mut Cx<Self>) {
        let log = match result {
            Ok(UserResult::Done { .. }) => {
                let done = Phrase::Fetched(self.named_remote(remote));

                return cx.tell_done(UiText::WorkFetching, done);
            }
            Ok(UserResult::Stopped) => {
                return cx.tell(UiText::WorkFetching, UiText::OperationStopped);
            }
            Ok(UserResult::Refused { log, .. }) => log,
            Err(error) => {
                let failure = error.of(UiText::FetchFailed);

                return self.tell_refusal(UiText::WorkFetching, failure, cx);
            }
        };
        let failure = refused(UiText::FetchFailed, refusal(&log), &log);
        self.tell_refusal(UiText::WorkFetching, failure, cx);
    }

    /// Сливает ветку в текущую.
    pub(super) fn merge_branch(&mut self, branch: &ListedBranch, cx: &mut Cx<Self>) {
        self.withdraw(UiText::WorkMerging, cx);
        let source = match &branch.remote {
            Some(remote) => MergeSource::remote(&RemoteBranch::new(remote, &branch.name)),
            None => MergeSource::local(&branch.name),
        };
        let write = GitWrite::new(move |system, root, _| merge(system, root, &source));
        let write = write.shown_as(UiText::WorkMerging).changing_files();
        self.enqueue(write, Purpose::Apply(Operation::Merge), cx);
    }

    /// Сравнивает ветку с текущей: показывает, что появилось в ней после общего предка.
    fn compare_branch(&self, branch: &ListedBranch, cx: &mut Cx<Self>) {
        let reference = match &branch.remote {
            Some(remote) => RemoteBranch::new(remote, &branch.name).reference(),
            None => format!("refs/heads/{}", branch.name),
        };
        let remote = branch.remote.as_deref();
        let remote = remote.unwrap_or(self.local_branches.remote()).to_owned();
        let root = self.root.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            let new = match system.ask_git(&root, &queries::commit(&reference), LOCAL_TIMEOUT) {
                Ok(commit) => commit,
                Err(error) if is_silent_refusal("rev-parse", &error) => {
                    return Err(Phrase::BranchNotFetched(shown(remote)).into());
                }
                Err(error) => return Err(error),
            };
            // У веток без общего предка он пуст: тогда новым считается всё.
            let ancestor = queries::merge_base("HEAD", &new);
            let ancestor = match system.ask_git(&root, &ancestor, LOCAL_TIMEOUT) {
                Ok(ancestor) => Some(ancestor),
                Err(error) if is_silent_refusal("merge-base", &error) => None,
                Err(error) => return Err(error),
            };

            Ok((ancestor, new))
        });
        cx.query(query.in_slot(COMPARED), VcsMsg::BranchCompared);
    }

    pub(super) fn branch_compared(
        &mut self,
        answer: Answer<Result<(Option<String>, String), Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let (old, new) = match answer {
            Answer::Cached(Ok(commits)) | Answer::Fresh(Ok(commits)) => commits,
            Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) => {
                return cx.tell_failure(UiText::CompareItem, error);
            }
            Answer::Failed => return cx.tell_failure(UiText::CompareItem, UiText::InternalError),
        };
        cx.send(DiffsMsg::Compare(CompareRequest {
            source: ComparedSource::Commits { old, new },
            file: None,
            start_at: StartAt::First,
            keeps_focus: false,
        }));
    }

    pub(super) fn ask_branch_menu(&self, branch: ListedBranch, at: Point, cx: &mut Cx<Self>) {
        let is_free = !branch.is_current && !branch.is_in_worktree;
        let is_own = branch.remote.is_none();
        let is_protected = is_protected(&branch.name);
        // Enter в списке делает то, ради чего его открыли.
        let accepted_item = match self.branches.get(&()).is_some_and(Branches::is_for_merge) {
            true => BranchMenuItem::Merge,
            false => BranchMenuItem::Switch,
        };
        let entries = [
            (
                BranchMenuItem::Switch,
                Icon::Check,
                t(UiText::SwitchItem).to_owned(),
                is_free,
            ),
            (
                BranchMenuItem::NewFrom,
                Icon::Plus,
                Phrase::NewBranchFrom(shown(&branch.name)).to_string(),
                true,
            ),
            (
                BranchMenuItem::Merge,
                Icon::Merge,
                Phrase::MergeInto(shown(&branch.name)).to_string(),
                !branch.is_current,
            ),
            (
                BranchMenuItem::Compare,
                Icon::Split,
                t(UiText::CompareItem).to_owned(),
                !branch.is_current,
            ),
            (
                BranchMenuItem::Rename,
                Icon::Pencil,
                t(UiText::RenameItem).to_owned(),
                is_own && !is_protected,
            ),
            (
                BranchMenuItem::Delete,
                Icon::Trash,
                t(UiText::Delete).to_owned(),
                is_own && is_free && !is_protected,
            ),
        ];
        let (kinds, items): (Vec<BranchMenuItem>, Vec<Item>) = (entries.into_iter())
            .filter(|(_, _, _, is_shown)| *is_shown)
            .map(|(kind, icon, text, _)| {
                let item = Item {
                    text,
                    icon: Some(ItemIcon::Action(icon)),
                    key: (kind == accepted_item).then_some(KeyAction::ListAccept),
                    ..Item::default()
                };

                (kind, item)
            })
            .unzip();
        let request = MenuRequest {
            cause: None,
            anchor: Anchor::Point(at),
            items,
            two_line_rows: false,
            locations_header: None,
        };
        cx.ask::<Popup>(PopupRequest::Menu(request), BRANCH_MENU, move |reply| {
            let chosen_item = match reply {
                Reply::Answered(PopupAnswer::Item { item, .. }) => kinds.get(item).copied(),
                _ => None,
            };

            VcsMsg::BranchMenuChosen(branch.clone(), chosen_item)
        });
    }

    pub(super) fn branch_menu_chosen(
        &mut self,
        branch: ListedBranch,
        chosen_item: Option<BranchMenuItem>,
        cx: &mut Cx<Self>,
    ) {
        let Some(chosen_item) = chosen_item else {
            return;
        };
        self.branches.remove(&(), cx);
        match chosen_item {
            BranchMenuItem::Switch => self.start_switch(branch.name, branch.remote, cx),
            BranchMenuItem::NewFrom if branch.is_current => {
                self.open_new_branch(BranchBase::Current, cx);
            }
            BranchMenuItem::NewFrom => {
                let base = match branch.remote {
                    Some(remote) => BranchBase::Remote(RemoteBranch::new(remote, branch.name)),
                    None => BranchBase::Local(branch.name),
                };
                self.open_new_branch(base, cx);
            }
            BranchMenuItem::Merge => {
                self.start_branch_change(BranchChange::Merge(branch), cx);
            }
            BranchMenuItem::Compare => self.compare_branch(&branch, cx),
            BranchMenuItem::Rename => self.open_rename(branch.name, cx),
            BranchMenuItem::Delete => self.check_deletion(branch.name, cx),
        }
    }
}
