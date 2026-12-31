//! Прерванное обновление ветки: git начал записывать файлы нового коммита и не закончил. Перед
//! действием с веткой такая рабочая копия узнаётся, и вместо отказа git предлагается довести
//! обновление до конца.

use std::path::Path;

use pepe_lib::{
    infra::{failure::Failure, process::LOCAL_TIMEOUT},
    log,
    vcs::{
        args::GitArgs,
        commands,
        objects::{Object, ObjectRef},
        path::RepoPath,
        queries,
        remote::refusal,
        remotes::RemoteBranch,
        unfinished_update::{UpdateProgress, progress},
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
    system::{Observer, System, UserResult},
};

pub(super) const UPDATE_CHECK: RequestSlot = RequestSlot::new("unfinished-update");

/// Сколько прежних мест ветки сервера проверяется: после прерванного обновления её могли забрать
/// ещё раз, и целью было одно из них.
const CHECKED_TARGETS: usize = 10;

/// Сколько файлов перечисляет окошко.
const MAX_SHOWN_FILES: usize = 100;

fn commit_of(system: &dyn System, root: &Path, name: &str) -> Option<String> {
    system
        .ask_git(root, &queries::commit(name), LOCAL_TIMEOUT)
        .ok()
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
    if !system.ask_git(root, &queries::is_changed(), LOCAL_TIMEOUT)? {
        return Ok(None);
    }
    let reference = pair.reference();
    let former = queries::former_commits(&reference, CHECKED_TARGETS);
    // Без журнала ссылки известно только нынешнее место.
    let former = system.ask_git(root, &former, LOCAL_TIMEOUT);
    let mut targets: Vec<String> = commit_of(system, root, &reference).into_iter().collect();
    for target in former.unwrap_or_default() {
        if !targets.contains(&target) {
            targets.push(target);
        }
    }
    let is_ahead = |target: &String| {
        let is_ancestor = queries::is_ancestor(&head, target);

        *target != head && system.ask_git(root, &is_ancestor, LOCAL_TIMEOUT).is_ok()
    };
    targets.retain(is_ahead);
    if targets.is_empty() {
        return Ok(None);
    }
    let copy = system.working_tree(root, git_dir)?;
    let changes_since = |target: &str| {
        let changes = queries::tree_changes(&head, target);

        system.ask_git(root, &changes, LOCAL_TIMEOUT)
    };
    let copy = changes_since(&copy)?;
    let mut closest: Option<Box<UnfinishedUpdate>> = None;
    for target in targets {
        let changes = changes_since(&target)?;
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
        let count = queries::commit_count(&format!("{head}..{target}"));
        let commit_count = system.ask_git(root, &count, LOCAL_TIMEOUT)?;
        closest = Some(Box::new(UnfinishedUpdate {
            branch: pair.name.clone(),
            target,
            commit_count,
            progress,
        }));
        if is_certain {
            break;
        }
    }

    Ok(closest)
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
    let run = |command: &GitArgs| system.git_command_for_user(root, command, &Observer::NONE);
    let UpdateProgress {
        written, cut_off, ..
    } = &found.progress;
    let restore = commands::restore_at(&found.target, cut_off);
    let steps = [
        (restore, cut_off),
        (commands::index_as_on_disk(written), written),
    ];
    for (command, paths) in steps {
        if paths.is_empty() {
            continue;
        }
        let result = run(&command)?;
        if !matches!(result, UserResult::Done { .. }) {
            return Ok(result);
        }
    }

    run(&commands::fast_forward(&found.target))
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
fn file_rows(paths: &[RepoPath]) -> Vec<QuestionRow> {
    let row = |path: &RepoPath| {
        let (folder, name) = path.shown_parts();

        QuestionRow {
            icon: None,
            name: name.into_text(),
            detail: folder.into_text(),
            aside: QuestionAside::Text(String::new()),
        }
    };

    paths.iter().take(MAX_SHOWN_FILES).map(row).collect()
}
