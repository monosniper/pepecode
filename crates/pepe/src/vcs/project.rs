//! Вопросы git о проекте: ветки, состояния файлов, слежка за `.git`.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_lib::{
    infra::{failure::Failure, process::LOCAL_TIMEOUT},
    vcs::{
        queries,
        remotes::RemoteBranch,
        repository::{LOCAL_BRANCHES_COMMAND, local_branches, operation},
        status::{RepositoryStatus, StatusEntry},
        submodules::Submodule,
    },
};
use pepe_ui::{
    draw::title::{HeadingMark, MarkKind},
    git_status::GitStatus,
    text::{UiText, t},
};

use super::{
    LOCAL_BRANCHES, REQUIREMENT_REQUEST, STATUS_DELAY, STATUSES, VERSION_CHECK, Vcs,
    branch_actions::{BRANCH_MENU, BRANCH_QUESTION, COMPARED, DELETE_CHECK},
    msg::{LocalBranches, VcsMsg},
    remote::{DIALOG, PUSH_PLAN, REMOTE_MENU, SERVER_COMMITS},
    request_restore::LEFT_REQUEST,
    review::LAID_OUT,
    submodules::repository_status,
    unfinished::UPDATE_CHECK,
    view::{BranchLabelView, ComparedCommitView, RepositoryView},
};
use crate::{
    disk::msg::DiskMsg,
    exec::{
        ComponentId, Cx, Reply,
        view::Project,
        work::{
            Answer, DependsOn, Invalidation, Query, SubscriptionSender, SubscriptionSource,
            WorkQueue,
        },
    },
    files::view::FileDecorationsView,
    requirements::{
        Requirements,
        msg::{Purpose, RequirementAnswer, RequirementQuestion},
    },
    status::msg::Offers,
    system::{FileChange, StatusAnswer, System, WatchEvent},
};

/// Каталоги, в которых git хранит HEAD, индекс и ветки проекта `root`: у рабочей копии `git
/// worktree` свой каталог и общий, у проекта из подкаталога репозитория - каталог предка. Пусто -
/// репозитория нет.
fn git_dirs(system: &dyn System, root: &Path) -> Vec<PathBuf> {
    let arguments = [
        "rev-parse",
        "--path-format=absolute",
        "--git-dir",
        "--git-common-dir",
    ];
    if let Ok(output) = system.git(root, &arguments, LOCAL_TIMEOUT) {
        let mut dirs: Vec<PathBuf> = output.lines().map(PathBuf::from).collect();
        dirs.dedup();

        return dirs;
    }
    // Программы git может не быть, или она слишком старая, а говорят об этом, только если
    // репозиторий есть.
    let exists = |git_dir: &PathBuf| system.stamp(git_dir).is_ok_and(|it| it.is_some());
    let mut known_dirs = root.ancestors().map(|directory| directory.join(".git"));

    known_dirs.find(exists).into_iter().collect()
}

/// Основная ветка сервера `remote`: та, на которую он указывает сам, `main` или `master`.
fn main_branch(system: &dyn System, root: &Path, remote: &str) -> Option<RemoteBranch> {
    let reference = |name| RemoteBranch::new(remote, name).reference();
    let head = ["symbolic-ref", "-q", &reference("HEAD")];
    if let Ok(name) = system.git(root, &head, LOCAL_TIMEOUT) {
        return RemoteBranch::of_reference(remote, name.trim());
    }
    let known = [
        "for-each-ref",
        "--count=1",
        "--format=%(refname)",
        &reference("main"),
        &reference("master"),
    ];
    let name = system.git(root, &known, LOCAL_TIMEOUT).ok()?;

    RemoteBranch::of_reference(remote, name.trim())
}

struct GitWatch(PathBuf);

impl SubscriptionSource for GitWatch {
    type Item = WatchEvent;

    fn open(self, system: &dyn System, sender: SubscriptionSender<WatchEvent>) {
        system.watch(self.0, sender);
    }
}

/// Файлы, которые могла переписать команда git, не сдвинув HEAD: их состояния до неё (`old`) или
/// после (`new`) отличаются от последнего коммита.
fn rewritten_files(toplevel: &Path, old: &[StatusEntry], new: &[StatusEntry]) -> Vec<FileChange> {
    let mut changes = BTreeMap::new();
    let entries = old.iter().chain(new);
    for entry in entries.filter(|entry| entry.status() != GitStatus::Ignored) {
        let is_modified = matches!(entry.status(), GitStatus::Modified | GitStatus::Conflict);
        for path in entry.original.iter().chain([&entry.path]) {
            *changes.entry(path).or_insert(false) |= !is_modified;
        }
    }

    (changes.into_iter())
        .filter_map(|(path, existence_changed)| {
            Some(FileChange {
                path: path.on_disk(toplevel)?,
                existence_changed,
            })
        })
        .collect()
}

impl Vcs {
    pub(super) fn has_project(&self) -> bool {
        !self.root.as_os_str().is_empty()
    }

    /// Открыт другой проект: ветки, состояния и слежка начинаются заново, и вопрос о программе git
    /// снова можно задать.
    pub(super) fn project_changed(&mut self, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&()).cloned().unwrap_or_default();
        if root == self.root {
            return;
        }
        self.root = root;
        self.git_requirement_asked = false;
        self.branches.remove(&(), cx);
        self.branch_form.remove(&(), cx);
        self.close_requests(cx);
        cx.cancel(LAID_OUT);
        cx.cancel(LEFT_REQUEST);
        self.laid_out_request = None;
        self.rewritten_entries = None;
        self.sync_review(cx);
        self.forget_waiting_writes(cx);
        self.branch_switch = self.running_switch();
        self.offers = Offers::default();
        self.forget_repo(cx);
        self.git_watches.clear();
        self.submodule_watches.clear();
        self.forget_lfs(cx);
        self.forget_remote_branches(cx);
        // Проверки, меню и вопросы относились к веткам прежнего проекта.
        for slot in [
            COMPARED,
            BRANCH_MENU,
            BRANCH_QUESTION,
            DELETE_CHECK,
            PUSH_PLAN,
            SERVER_COMMITS,
            DIALOG,
            REMOTE_MENU,
            UPDATE_CHECK,
            VERSION_CHECK,
        ] {
            cx.cancel(slot);
        }
        self.ask_local_branches(cx);
        self.publish_compared_commit(cx);
        self.ask_review(cx);
    }

    /// Забывает репозиторий прежнего проекта: без него не бывает ни состояний, ни авторов.
    fn forget_repo(&mut self, cx: &mut Cx<Self>) {
        self.local_branches.git_dirs.clear();
        self.local_branches.locals.clear();
        self.local_branches.head = None;
        self.local_branches.is_at_original_head = false;
        if !self.has_project() {
            self.local_branches = LocalBranches::default();
            self.file_decorations.remove(&ComponentId::Vcs, cx);
        }
        self.repository.remove(&(), cx);
        self.compared_commit.remove(&(), cx);
        self.publish_heading(cx);
    }

    pub(super) fn publish_compared_commit(&mut self, cx: &mut Cx<Self>) {
        let (toplevel, commit) = match self.review() {
            Some(review) => (&self.root, Some(&review.request.base)),
            None => (
                &self.local_branches.toplevel,
                (self.local_branches.head.as_ref()).filter(|_| self.local_branches.has_repo()),
            ),
        };
        let compared_commit =
            commit
                .filter(|_| self.has_project())
                .map(|commit| ComparedCommitView {
                    toplevel: toplevel.clone(),
                    commit: commit.clone(),
                    is_review: self.review().is_some(),
                });
        match compared_commit {
            Some(compared_commit) if self.compared_commit.get(&()) != Some(&compared_commit) => {
                _ = self.compared_commit.insert((), compared_commit, cx);
            }
            Some(_) => {}
            None => _ = self.compared_commit.remove(&(), cx),
        }
    }

    /// Метки ветки: сколько коммитов не отправлено и не забрано, начато ли слияние.
    fn marks(&self) -> Vec<HeadingMark> {
        let (ahead, behind) =
            (self.local_branches.current()).map_or((0, 0), |branch| (branch.ahead, branch.behind));
        let counts = [
            (ahead, '↑', MarkKind::Ahead),
            (behind, '↓', MarkKind::Behind),
        ];
        let counts = counts.into_iter().filter(|(count, ..)| *count > 0);
        let merging = self.local_branches.operation.map(|_| HeadingMark {
            text: t(UiText::MergingMark).into(),
            kind: MarkKind::Merging,
        });

        counts
            .map(|(count, arrow, kind)| HeadingMark {
                text: format!("{arrow}{count}"),
                kind,
            })
            .chain(merging)
            .collect()
    }

    pub(super) fn publish_heading(&mut self, cx: &mut Cx<Self>) {
        if !self.has_project() || self.review().is_some() {
            self.heading.remove(&(), cx);
            return;
        }
        let heading = match &self.branch_switch {
            Some(branch_switch) => BranchLabelView {
                branch: branch_switch.name.clone(),
                switching_since: Some(branch_switch.started_at),
                marks: Vec::new(),
            },
            None => BranchLabelView {
                branch: self.local_branches.current_branch.clone(),
                switching_since: None,
                marks: self.marks(),
            },
        };
        if self.heading.get(&()) != Some(&heading) {
            self.heading.insert((), heading, cx);
        }
    }

    /// Спрашивает текущую и локальные ветки проекта; у запроса на слияние они не нужны.
    pub(super) fn ask_local_branches(&self, cx: &mut Cx<Self>) {
        if !self.has_project() || self.review().is_some() {
            return;
        }
        let root = self.root.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            let current_branch = system.git(
                &root,
                &["symbolic-ref", "--short", "-q", "HEAD"],
                LOCAL_TIMEOUT,
            );
            let head = system.git(
                &root,
                &["rev-parse", "-q", "--verify", "HEAD"],
                LOCAL_TIMEOUT,
            );
            let original_head = system.git(
                &root,
                &["rev-parse", "-q", "--verify", "ORIG_HEAD"],
                LOCAL_TIMEOUT,
            );
            let is_at_original_head = head.is_ok() && head == original_head;
            let branches = system.git(&root, &LOCAL_BRANCHES_COMMAND, LOCAL_TIMEOUT);
            let git_dirs = git_dirs(system, &root);
            let exists = |path: &Path| system.stamp(path).is_ok_and(|stamp| stamp.is_some());
            let toplevel = match git_dirs.is_empty() {
                true => Err(UiText::NoRepository.into()),
                false => system.git(&root, &["rev-parse", "--show-toplevel"], LOCAL_TIMEOUT),
            };

            let current_branch = current_branch.unwrap_or_default().trim().to_owned();
            let remotes = system.ask_git(&root, &queries::remotes(), LOCAL_TIMEOUT);
            let remotes = remotes.unwrap_or_default();

            LocalBranches {
                locals: local_branches(&branches.unwrap_or_default()),
                operation: (git_dirs.first()).and_then(|git_dir| operation(git_dir, exists)),
                toplevel: toplevel.map_or_else(|_| root.clone(), |it| it.trim_end().into()),
                head: head.ok().map(|head| head.trim().to_owned()),
                is_at_original_head,
                main_branch: main_branch(system, &root, remotes.of(&current_branch)),
                current_branch,
                remotes,
                git_dirs,
            }
        });
        cx.query(query.in_slot(LOCAL_BRANCHES), VcsMsg::LocalBranches);
    }

    pub(super) fn local_branches_received(&mut self, branches: LocalBranches, cx: &mut Cx<Self>) {
        // Вопрос мог уйти до того, как открыли запрос на слияние.
        if self.review().is_some() {
            return;
        }
        let repo_appeared = branches.has_repo() && !self.local_branches.has_repo();
        let old_head = self.local_branches.head.take();
        let moved_head = old_head.zip(branches.head.clone());
        let is_remote_changed = branches.remote() != self.local_branches.remote();
        self.local_branches = branches;
        self.forget_finished_switch();
        if is_remote_changed {
            self.forget_remote_branches(cx);
        }
        let git_dirs = &self.local_branches.git_dirs;
        self.git_watches.retain(|dir, _| git_dirs.contains(dir));
        for dir in git_dirs {
            if !self.git_watches.contains_key(dir) {
                let subscription = cx.subscribe(GitWatch(dir.clone()), VcsMsg::GitDirChanged);
                self.git_watches.insert(dir.clone(), subscription);
            }
        }
        self.publish_heading(cx);
        self.publish_repository(None, cx);
        self.publish_compared_commit(cx);
        self.drop_unsearched_pointers(cx);
        self.update_rows(true, cx);
        if self.local_branches.has_repo() {
            self.require_git(cx);
        }
        if repo_appeared {
            self.ask_statuses(cx);
            self.ask_shown_blame(cx);
        }
        if let Some((old, new)) = moved_head.filter(|(old, new)| old != new) {
            let toplevel = self.local_branches.toplevel.clone();
            self.ask_head_changes((old, new), toplevel, cx);
        }
    }

    /// Спрашивает, какие файлы различаются в коммитах `old` и `new`: HEAD сдвинулся, и на диске
    /// они сменились, даже если за их каталогами никто не следит.
    pub(super) fn ask_head_changes(
        &self,
        (old, new): (String, String),
        toplevel: PathBuf,
        cx: &mut Cx<Self>,
    ) {
        let root = self.root.clone();
        let project = root.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            let query = queries::changes_between(&old, &new);
            let changes = system.ask_git(&root, &query, LOCAL_TIMEOUT);
            let changes = (changes.unwrap_or_default().into_iter()).filter_map(|change| {
                Some(FileChange {
                    path: change.path.on_disk(&toplevel)?,
                    existence_changed: matches!(
                        change.status,
                        GitStatus::Added | GitStatus::Deleted
                    ),
                })
            });

            changes.collect::<Vec<_>>()
        });
        cx.query(query, move |answer| VcsMsg::HeadMoved {
            root: project.clone(),
            answer,
        });
    }

    /// Файлы, изменённые сдвигом HEAD, сменились на диске; ответ о прежнем проекте не нужен.
    pub(super) fn head_moved(
        &mut self,
        root: &Path,
        answer: Answer<Vec<FileChange>>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Cached(changes) | Answer::Fresh(changes)) = answer else {
            return;
        };
        if root == self.root && !changes.is_empty() {
            cx.send(DiskMsg::GitChanged(changes));
        }
    }

    /// Состояния файлов могли смениться: спросить о них через `STATUS_DELAY`, если срок ещё не
    /// назначен.
    pub(super) fn schedule_statuses(&mut self, cx: &Cx<Self>) {
        if self.local_branches.has_repo() && self.review().is_none() {
            self.status_deadline.get_or_insert(cx.now + STATUS_DELAY);
        }
    }

    /// Спрашивает состояния файлов: сначала придёт сохранённый ответ, за ним свежий.
    pub(super) fn ask_statuses(&mut self, cx: &mut Cx<Self>) {
        self.status_deadline = None;
        // Вместе с индексом могли смениться ветка, её место и начатое слияние.
        if std::mem::take(&mut self.has_git_dir_changed) {
            self.ask_local_branches(cx);
        }
        self.ask_lfs_pointers(false, cx);
        if !self.has_project() || self.review().is_some() {
            return;
        }
        self.status_request += 1;
        let (request, root) = (self.status_request, self.root.clone());
        let cache_key = format!("status {root:?}");
        let query = Query::new(WorkQueue::Git, move |system| {
            StatusAnswer(repository_status(system, &root).map(Arc::new))
        });
        let query = query
            .cached_for(DependsOn::Project, cache_key)
            .in_slot(STATUSES);
        cx.query(query, move |answer| VcsMsg::Statuses(request, answer));
    }

    pub(super) fn statuses_received(
        &mut self,
        request: u64,
        answer: Answer<StatusAnswer>,
        cx: &mut Cx<Self>,
    ) {
        if request != self.status_request || !self.has_project() {
            return;
        }
        let status = match answer {
            Answer::Cached(StatusAnswer(status)) | Answer::Fresh(StatusAnswer(status)) => status,
            Answer::Failed => None,
        };
        // Git не ответил: известные состояния вернее пустых.
        if status.is_none()
            && self.local_branches.has_repo()
            && self.file_decorations.get(&ComponentId::Vcs).is_some()
        {
            return;
        }
        if let Some(status) = &status
            && let Some(old_entries) = self.rewritten_entries.take()
        {
            let changes = rewritten_files(&status.toplevel, &old_entries, &status.entries);
            if !changes.is_empty() {
                cx.send(DiskMsg::GitChanged(changes));
            }
        }
        let status = status.unwrap_or_else(|| {
            let (entries, submodules) = (Vec::new(), Vec::new());

            Arc::new(RepositoryStatus::new(PathBuf::new(), entries, submodules))
        });
        let statuses = Arc::clone(&status.by_path);
        self.watch_submodules(&status, cx);
        self.publish_repository(Some(&status), cx);
        let decorations = FileDecorationsView::Git {
            root: self.root.clone(),
            statuses,
        };
        if self.file_decorations.get(&ComponentId::Vcs) != Some(&decorations) {
            self.file_decorations
                .insert(ComponentId::Vcs, decorations, cx);
        }
    }

    /// Следит за каталогами git подмодулей: они лежат отдельно от каталога проекта.
    fn watch_submodules(&mut self, status: &RepositoryStatus, cx: &mut Cx<Self>) {
        let git_dirs: Vec<&PathBuf> = (status.submodules.iter())
            .filter_map(Submodule::git_dir)
            .collect();
        self.submodule_watches
            .retain(|dir, _| git_dirs.contains(&dir));
        for dir in git_dirs {
            if !self.submodule_watches.contains_key(dir) {
                let subscription = cx.subscribe(GitWatch(dir.clone()), VcsMsg::GitDirChanged);
                self.submodule_watches.insert(dir.clone(), subscription);
            }
        }
    }

    /// Публикует репозиторий с состояниями из `status`; без них остаются прежние. Пока состояний
    /// нет, вида нет: список изменений был бы пуст, а это неправда.
    fn publish_repository(&mut self, status: Option<&RepositoryStatus>, cx: &mut Cx<Self>) {
        let old = self.repository.get(&());
        let is_fresh = status.is_some();
        let known = match status {
            Some(status) => Some((Arc::clone(&status.entries), Arc::clone(&status.submodules))),
            None => old.map(|old| (Arc::clone(&old.entries), Arc::clone(&old.submodules))),
        };
        let git_dir = self.local_branches.git_dirs.first();
        let (Some((entries, submodules)), Some(git_dir)) = (known, git_dir) else {
            self.repository.remove(&(), cx);
            return;
        };
        let serial = old.map_or(0, |old| old.serial) + u64::from(is_fresh);
        let repository = RepositoryView {
            toplevel: self.local_branches.toplevel.clone(),
            git_dir: git_dir.clone(),
            branch: self.local_branches.current_branch.clone(),
            operation: self.local_branches.operation,
            entries,
            submodules,
            serial,
        };
        if old != Some(&repository) {
            self.repository.insert((), repository, cx);
        }
    }

    /// Объявляет ответы git о путях `paths` устаревшими; `all` - вообще все ответы.
    pub(super) fn outdate(&mut self, paths: &[PathBuf], all: bool, cx: &mut Cx<Self>) {
        match all {
            true => cx.invalidate_answers(WorkQueue::Git, Invalidation::All),
            false => {
                // Ответ о директории устарел вместе с ответами о её файлах.
                let folders = paths.iter().filter_map(|path| path.parent());
                let folders: BTreeSet<&Path> = folders.collect();
                for path in paths.iter().map(PathBuf::as_path).chain(folders) {
                    cx.invalidate_answers(WorkQueue::Git, Invalidation::File(path.to_owned()));
                }
            }
        }
        self.schedule_statuses(cx);
    }

    /// Просит `Requirements` проверить, установлена ли программа git: один раз на проект.
    fn require_git(&mut self, cx: &mut Cx<Self>) {
        if std::mem::replace(&mut self.git_requirement_asked, true) {
            return;
        }
        let question = RequirementQuestion::Programs {
            programs: vec!["git"],
            purpose: Purpose::Git,
        };
        cx.ask::<Requirements>(question, REQUIREMENT_REQUEST, VcsMsg::RequirementAnswered);
        let query = Query::new(WorkQueue::Git, |system| system.git_refusal());
        cx.query(query.in_slot(VERSION_CHECK), VcsMsg::GitVersionChecked);
    }

    /// Git старше наименьшего: ни одна служебная команда не идёт, и почему - сказано один раз на
    /// проект.
    pub(super) fn git_version_checked(&self, answer: Answer<Option<Failure>>, cx: &mut Cx<Self>) {
        if let Answer::Cached(Some(refusal)) | Answer::Fresh(Some(refusal)) = answer {
            cx.tell_failure(UiText::WorkBranching, refusal);
        }
    }

    /// Git установлен: ветки спрашиваются заново, файлы сверяются с диском.
    pub(super) fn requirement_answered(
        &mut self,
        reply: Reply<RequirementAnswer>,
        cx: &mut Cx<Self>,
    ) {
        match reply {
            Reply::Answered(RequirementAnswer::Installed) => {
                self.git_requirement_asked = false;
                self.ask_local_branches(cx);
                self.recheck_everything(cx);
            }
            // Ответа не было: спросить можно снова.
            Reply::ServiceReset => self.git_requirement_asked = false,
            _ => {}
        }
    }

    /// На диске могло смениться всё: ответы git устарели, остальные компоненты проверяют своё сами.
    pub(super) fn recheck_everything(&mut self, cx: &mut Cx<Self>) {
        self.outdate(&[], true, cx);
        cx.send(DiskMsg::CheckEverything);
    }

    /// Каталог `.git` сменился: всё, что было известно от git, устарело.
    pub(super) fn git_dir_changed(&mut self, event: WatchEvent, cx: &mut Cx<Self>) {
        match event {
            WatchEvent::Paths(_) => {
                self.outdate(&[], true, cx);
                self.has_git_dir_changed = true;
            }
            WatchEvent::EventsLost => {
                self.outdate(&[], true, cx);
                self.ask_local_branches(cx);
            }
            WatchEvent::Refused(error) => {
                cx.tell_failure(UiText::Changes, error);
            }
        }
    }
}
