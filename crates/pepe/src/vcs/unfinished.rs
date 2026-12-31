//! Прерванное обновление ветки: git начал записывать файлы нового коммита и не закончил. Перед
//! действием с веткой такая рабочая копия узнаётся, и вместо отказа git предлагается довести
//! обновление до конца.

use std::path::Path;

use pepe_lib::{
    infra::{failure::Failure, process::LOCAL_TIMEOUT},
    log,
    vcs::{
        objects::{Object, ObjectRef},
        remote::refusal,
        remotes::RemoteBranch,
        unfinished_update::{TreeChanges, progress, tree_changes, tree_changes_command},
    },
};
use pepe_ui::text::{Phrase, UiText, shown, t};

use super::{
    Vcs,
    msg::{BranchChange, GitWrite, RemoteQuestion, UnfinishedUpdate, VcsMsg, WriteResult},
    offers::refused,
    writes::Purpose,
};
use crate::{
    exec::{
        Cx,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    popup::msg::{PopupQuestion, QuestionAside, QuestionOption, QuestionRow},
    system::{System, UserResult},
};

pub(super) const UPDATE_CHECK: RequestSlot = RequestSlot::new("unfinished-update");

/// Сколько прежних мест ветки сервера проверяется: после прерванного обновления её могли забрать
/// ещё раз, и целью было одно из них.
const CHECKED_TARGETS: &str = "-n10";

/// Сколько файлов перечисляет окошко.
const MAX_SHOWN_FILES: usize = 100;

fn commit_of(system: &dyn System, root: &Path, name: &str) -> Option<String> {
    let commit = system.git(root, &["rev-parse", "-q", "--verify", name], LOCAL_TIMEOUT);

    Some(commit.ok()?.trim().to_owned())
}

fn changes_between(
    system: &dyn System,
    root: &Path,
    old: &str,
    new: &str,
) -> Result<TreeChanges, Failure> {
    let output = system.git(root, &tree_changes_command(old, new), LOCAL_TIMEOUT)?;

    Ok(tree_changes(&output))
}

/// Начинается ли содержимое `whole` с содержимого `start`; оба названы хешами.
fn is_start_of(system: &dyn System, root: &Path, start: &str, whole: &str) -> bool {
    let read = |hash: &str| match system.git_object_ref(root, &ObjectRef::Blob(hash.to_owned())) {
        Ok(Object::Bytes(bytes)) => Some(bytes),
        _ => None,
    };

    matches!((read(start), read(whole)), (Some(start), Some(whole)) if whole.starts_with(&start))
}

/// Ищет в рабочей копии `root` прерванный переход ветки на коммит, который был у её пары `pair`.
/// `None` - файлы не похожи ни на один такой переход.
fn find(
    system: &dyn System,
    (root, git_dir): (&Path, &Path),
    pair: &RemoteBranch,
) -> Result<Option<Box<UnfinishedUpdate>>, Failure> {
    let head = commit_of(system, root, "HEAD");
    let Some(head) =
        head.filter(|head| commit_of(system, root, "ORIG_HEAD").as_ref() == Some(head))
    else {
        return Ok(None);
    };
    let status = ["status", "--porcelain", "--no-renames", "-z"];
    if system.git(root, &status, LOCAL_TIMEOUT)?.is_empty() {
        return Ok(None);
    }
    let reference = pair.reference();
    let former = [
        "log",
        "-g",
        CHECKED_TARGETS,
        "--format=%H",
        &reference,
        "--",
    ];
    // Без журнала ссылки известно только нынешнее место.
    let former = system.git(root, &former, LOCAL_TIMEOUT).unwrap_or_default();
    let mut targets: Vec<String> = commit_of(system, root, &reference).into_iter().collect();
    for target in former.lines() {
        if !targets.iter().any(|known| known == target) {
            targets.push(target.to_owned());
        }
    }
    let is_ahead = |target: &String| {
        let arguments = ["merge-base", "--is-ancestor", &head, target];

        *target != head && system.git(root, &arguments, LOCAL_TIMEOUT).is_ok()
    };
    targets.retain(is_ahead);
    if targets.is_empty() {
        return Ok(None);
    }
    let copy = system.working_tree(root, git_dir)?;
    let copy = changes_between(system, root, &head, &copy)?;
    let mut closest: Option<Box<UnfinishedUpdate>> = None;
    for target in targets {
        let changes = changes_between(system, root, &head, &target)?;
        let progress = progress(&copy, &changes, |start, whole| {
            is_start_of(system, root, start, whole)
        });
        let (written_count, is_certain) = (progress.written.len(), progress.foreign.is_empty());
        let is_closer =
            (closest.as_ref()).is_none_or(|it| written_count > it.progress.written.len());
        // Без единого нового файла это не прерванное обновление, а правки пользователя.
        if written_count == 0 || !is_certain && !is_closer {
            continue;
        }
        let range = format!("{head}..{target}");
        let count = system.git(root, &["rev-list", "--count", &range, "--"], LOCAL_TIMEOUT)?;
        closest = Some(Box::new(UnfinishedUpdate {
            branch: pair.name.clone(),
            target,
            commit_count: count.trim().parse().unwrap_or(0),
            progress,
        }));
        if is_certain {
            break;
        }
    }

    Ok(closest)
}

fn joined(paths: &[String]) -> String {
    paths.iter().flat_map(|path| [&**path, "\0"]).collect()
}

/// Доводит обновление `expected` до конца. Записанные файлы попадают в индекс такими, какие они
/// есть, оборвавшиеся пишутся заново, и git продолжает перемотку с этого места: правку, которая
/// появилась после проверки, он не затрёт, а откажет.
fn finish(
    system: &dyn System,
    (root, git_dir): (&Path, &Path),
    pair: &RemoteBranch,
    expected: &UnfinishedUpdate,
) -> WriteResult {
    system.release_index(root, git_dir)?;
    let found = find(system, (root, git_dir), pair)?;
    let Some(found) = found.filter(|found| found.target == expected.target) else {
        return Err(UiText::FilesChangedSince.into());
    };
    if !found.progress.foreign.is_empty() {
        return Err(UiText::FilesChangedSince.into());
    }
    let run = |arguments: &[&str], paths: Option<&str>| {
        system.git_for_user(root, arguments, paths, &crate::system::Observer::NONE)
    };
    let source = format!("--source={}", found.target);
    let restore = [
        "--literal-pathspecs",
        "restore",
        &source,
        "--staged",
        "--worktree",
        "--pathspec-from-file=-",
        "--pathspec-file-nul",
    ];
    let add = [
        "update-index",
        "-z",
        "--add",
        "--remove",
        "--replace",
        "--stdin",
    ];
    let steps = [
        (&restore[..], &found.progress.cut_off),
        (&add[..], &found.progress.written),
    ];
    for (arguments, paths) in steps {
        if paths.is_empty() {
            continue;
        }
        let result = run(arguments, Some(&joined(paths)))?;
        if !matches!(result, UserResult::Done { .. }) {
            return Ok(result);
        }
    }

    run(&["merge", "--ff-only", "-q", &found.target], None)
}

impl Vcs {
    /// Начинает действие с веткой. Если похоже, что прежнее обновление прервано, сначала сверяет
    /// файлы: ответ придёт сообщением.
    pub(super) fn start_branch_change(&mut self, action: BranchChange, cx: &mut Cx<Self>) {
        if !self.is_ready_for_files_change(cx) {
            return;
        }
        let git_dir = self.local_branches.git_dirs.first().cloned();
        let pair = self.pair();
        let (Some(git_dir), Some(pair), true) =
            (git_dir, pair, self.local_branches.is_at_original_head)
        else {
            return self.run_branch_change(action, cx);
        };
        let toplevel = self.local_branches.toplevel.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            find(system, (&toplevel, &git_dir), &pair).unwrap_or_else(|error| {
                log!("прерванное обновление не проверено: {error}");

                None
            })
        });
        cx.query(query.in_slot(UPDATE_CHECK), move |answer| {
            VcsMsg::UpdateChecked(Box::new(action.clone()), answer)
        });
    }

    /// Пара открытой ветки на сервере.
    fn pair(&self) -> Option<RemoteBranch> {
        let branch = &self.local_branches.current_branch;

        (!branch.is_empty()).then(|| RemoteBranch::new(self.local_branches.remote(), branch))
    }

    fn run_branch_change(&mut self, action: BranchChange, cx: &mut Cx<Self>) {
        match action {
            BranchChange::Update(remote) => self.update_branch(remote, cx),
            BranchChange::MergeServer { remote, then_push } => {
                self.merge_server(remote, then_push, cx);
            }
            BranchChange::Merge(branch) => self.merge_branch(&branch, cx),
            BranchChange::Apply(operation, hash) => self.apply_commit(operation, hash, cx),
            BranchChange::Switch { name, remote } => self.request_switch(name, remote, cx),
            BranchChange::Create { name, base } => self.create_branch(name, base, true, cx),
        }
    }

    /// Делает действие после ответа: пока его ждали, текст могли поправить.
    fn run_checked_change(&mut self, action: BranchChange, cx: &mut Cx<Self>) {
        if self.is_ready_for_files_change(cx) {
            self.run_branch_change(action, cx);
        }
    }

    /// Пришло, прервано ли обновление: если нет, делает само действие, а если да - спрашивает.
    pub(super) fn update_checked(
        &mut self,
        action: BranchChange,
        answer: Answer<Option<Box<UnfinishedUpdate>>>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Cached(Some(update)) | Answer::Fresh(Some(update))) = answer else {
            return self.run_checked_change(action, cx);
        };
        let progress = &update.progress;
        let start = Phrase::UnfinishedUpdate {
            branch: shown(&update.branch),
            written: progress.written.len(),
            total: progress.total,
        };
        let foreign_count = progress.foreign.len();
        let is_certain = foreign_count == 0;
        let end = match is_certain {
            true => Phrase::UpdateCanBeFinished {
                untouched: progress.untouched_count,
            },
            false => Phrase::UpdateHasEdits(foreign_count),
        };
        let mut options = vec![QuestionOption::new(t(match is_certain {
            true => UiText::Dismiss,
            false => UiText::CloseItem,
        }))];
        // Обновить ветку поверх недописанного нельзя, а остальным действиям файлы могут не мешать.
        if !matches!(action, BranchChange::Update(_)) {
            options.push(QuestionOption::new(t(UiText::ContinueAsIs)));
        }
        if is_certain {
            options.push(QuestionOption::new(t(UiText::FinishUpdate)));
        }
        let question = PopupQuestion {
            title: t(UiText::UnfinishedUpdateTitle).into(),
            text: format!("{start} {end}"),
            rows: file_rows(&progress.foreign),
            primary: match is_certain {
                true => options.len() - 1,
                false => 0,
            },
            options,
            cancel: Some(0),
            warning: true,
            ..PopupQuestion::default()
        };
        self.ask_remote(
            RemoteQuestion::FinishUpdate(update, Box::new(action)),
            question,
            cx,
        );
    }

    /// Выбран вариант `option` вопроса о прерванном обновлении.
    pub(super) fn finish_answered(
        &mut self,
        update: UnfinishedUpdate,
        action: BranchChange,
        option: usize,
        cx: &mut Cx<Self>,
    ) {
        let is_update = matches!(action, BranchChange::Update(_));
        match option {
            0 => {}
            1 if !is_update => self.run_checked_change(action, cx),
            _ if self.is_ready_for_files_change(cx) => self.finish_update(update, cx),
            _ => {}
        }
    }

    fn finish_update(&mut self, update: UnfinishedUpdate, cx: &mut Cx<Self>) {
        let git_dir = self.local_branches.git_dirs.first().cloned();
        let (Some(git_dir), Some(pair)) = (git_dir, self.pair()) else {
            return;
        };
        self.withdraw(UiText::WorkFetching, cx);
        let toplevel = self.local_branches.toplevel.clone();
        let expected = update.clone();
        let write = GitWrite::new(move |system, _, _| {
            finish(system, (&toplevel, &git_dir), &pair, &expected)
        });
        let write = write.shown_as(UiText::WorkMerging).changing_files();
        self.enqueue(write, Purpose::FinishUpdate(Box::new(update)), cx);
    }

    pub(super) fn update_finished(
        &mut self,
        update: UnfinishedUpdate,
        result: WriteResult,
        cx: &mut Cx<Self>,
    ) {
        let log = match result {
            Ok(UserResult::Done { .. }) => {
                let done = Phrase::Updated {
                    branch: shown(&update.branch),
                    count: update.commit_count,
                };

                return cx.tell_done(UiText::WorkFetching, done);
            }
            Ok(UserResult::Refused { log, .. }) => log,
            Ok(UserResult::Stopped) => return,
            Err(error) => {
                let failure = error.of(UiText::BranchUpdateFailed);

                return self.tell_refusal(UiText::WorkFetching, failure, cx);
            }
        };
        let failure = refused(UiText::BranchUpdateFailed, refusal(&log), &log);
        self.tell_refusal(UiText::WorkFetching, failure, cx);
    }
}

/// Строки окошка о файлах; если их больше, чем перечислено, последняя говорит, сколько всего.
fn file_rows(paths: &[String]) -> Vec<QuestionRow> {
    let row = |path: &String| {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));

        QuestionRow {
            icon: None,
            name: name.to_owned(),
            detail: folder.to_owned(),
            aside: QuestionAside::Text(String::new()),
        }
    };

    paths.iter().take(MAX_SHOWN_FILES).map(row).collect()
}
