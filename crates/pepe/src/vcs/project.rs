//! Вопросы git о проекте: ветки, состояния файлов, изменённые файлы просмотра; слежка за `.git`.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_lib::{
    infra::process::LOCAL_TIMEOUT,
    vcs::{
        branch_review::GIT_NETWORK_TIMEOUT,
        git,
        repository::{LOCAL_BRANCHES_COMMAND, local_branches, operation},
        status::{STATUS_COMMAND, StatusEntry, entries, name_statuses, of_letter},
    },
};
use pepe_ui::{
    draw::title::{HeadingMark, MarkKind},
    git_status::GitStatuses,
    text::{Phrase, UiText, t},
};

use super::{
    LOCAL_BRANCHES, REQUIREMENT_REQUEST, REVIEWED, Review, STATUS_DELAY, STATUSES, Vcs,
    branches::{KNOWN_BRANCHES, REMOTE_BRANCHES},
    msg::{LocalBranches, VcsMsg},
    output_or_none,
    view::{BranchLabelView, ComparedCommitView, RepositoryView},
};
use crate::{
    disk::msg::DiskMsg,
    exec::{
        ComponentId, Cx, Reply,
        input::KeyAction,
        view::Project,
        work::{
            Answer, DependsOn, Invalidation, Query, SubscriptionSender, SubscriptionSource,
            WorkQueue,
        },
    },
    files::view::{FileDecorationsView, PanelTabView},
    requirements::{
        Requirements,
        msg::{Purpose, RequirementAnswer, RequirementQuestion},
    },
    status::msg::StatusMsg,
    system::{GitOutput, System, WatchEvent},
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
    // Программы git может не быть, а о ней спрашивают, только если репозиторий есть.
    let git_dir = root.join(".git");
    let exists = system.stamp(&git_dir).is_ok_and(|it| it.is_some());

    exists.then_some(git_dir).into_iter().collect()
}

/// Основная ветка сервера: `origin/main` или та, на которую он указывает сам.
fn main_branch(system: &dyn System, root: &Path) -> Option<String> {
    let head = ["symbolic-ref", "--short", "-q", "refs/remotes/origin/HEAD"];
    if let Ok(name) = system.git(root, &head, LOCAL_TIMEOUT) {
        return Some(name.trim().to_owned());
    }
    let known = [
        "for-each-ref",
        "--count=1",
        "--format=%(refname:short)",
        "refs/remotes/origin/main",
        "refs/remotes/origin/master",
    ];
    let name = system.git(root, &known, LOCAL_TIMEOUT).ok()?;

    Some(name.trim().to_owned()).filter(|name| !name.is_empty())
}

struct GitWatch(PathBuf);

impl SubscriptionSource for GitWatch {
    type Item = WatchEvent;

    fn open(self, system: &dyn System, sender: SubscriptionSender<WatchEvent>) {
        system.watch(self.0, sender);
    }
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
        self.changes.remove(&(), cx);
        self.remote_branches.clear();
        self.forget_waiting_writes(cx);
        self.toasts.remove(&(), cx);
        self.output.remove(&(), cx);
        self.forget_repo(cx);
        self.git_watches.clear();
        // Ветки origin прежнего проекта больше не нужны, а чтение у нового начинается сразу.
        cx.cancel(KNOWN_BRANCHES);
        cx.cancel(REMOTE_BRANCHES);
        (self.is_fetching_branches, self.has_remote_branches) = (false, false);
        self.ask_local_branches(cx);
        self.publish_compared_commit(cx);
        self.review_files(cx);
    }

    /// Спрашивает git о файлах, изменённых от ревизии просмотра: их имена красятся по состоянию.
    pub(super) fn review_files(&mut self, cx: &mut Cx<Self>) {
        let Some(Review { base, .. }) = &self.review else {
            return;
        };
        if !self.has_project() {
            return;
        }
        let (root, base) = (self.root.clone(), base.clone());
        let query = Query::new(WorkQueue::Git, move |system| {
            // Рабочий каталог просмотра - частичный клон: недостающее git дочитывает с сервера.
            let arguments = [
                "diff",
                "--relative",
                "--name-status",
                "--no-renames",
                "-z",
                &base,
                "HEAD",
            ];

            GitOutput(system.git(&root, &arguments, GIT_NETWORK_TIMEOUT).ok())
        });
        cx.query(query.in_slot(REVIEWED), VcsMsg::ChangedFilesListed);
    }

    pub(super) fn changed_files_received(&mut self, answer: Answer<GitOutput>, cx: &mut Cx<Self>) {
        let Some(output) = output_or_none(answer) else {
            self.show_list_pending = false;

            return cx.send(StatusMsg::Fail(t(UiText::ChangedFilesUnknown).into()));
        };
        let files = git::statuses(&output);
        if let Some(Review { label: Some(_), .. }) = &self.review {
            let tab = PanelTabView {
                label: UiText::Changes,
                count: files.len(),
                act: KeyAction::GitReview,
            };
            if self.changes_tab.get(&()) != Some(&tab) {
                self.changes_tab.insert((), tab, cx);
            }
        }
        if std::mem::take(&mut self.show_list_pending) {
            let rows = (files.iter())
                .map(|(status, file)| (format!("{status}  {file}"), self.root.join(file)));
            let rows = rows.collect();
            self.list_changes(rows, cx);
        }
        let statuses =
            (files.iter()).map(|(status, file)| (self.root.join(file), of_letter(status)));
        let decorations = FileDecorationsView::Git {
            root: self.root.clone(),
            statuses: Arc::new(GitStatuses::new(&self.root, statuses)),
        };
        if self.file_decorations.get(&ComponentId::Vcs) != Some(&decorations) {
            self.file_decorations
                .insert(ComponentId::Vcs, decorations, cx);
        }
    }

    /// Забывает репозиторий прежнего проекта: без него не бывает ни состояний, ни авторов.
    fn forget_repo(&mut self, cx: &mut Cx<Self>) {
        self.local_branches.git_dirs.clear();
        if !self.has_project() {
            self.local_branches = LocalBranches::default();
            self.file_decorations.remove(&ComponentId::Vcs, cx);
        }
        self.repository.remove(&(), cx);
        self.compared_commit.remove(&(), cx);
        self.publish_heading(cx);
    }

    pub(super) fn publish_compared_commit(&mut self, cx: &mut Cx<Self>) {
        let (toplevel, commit) = match &self.review {
            Some(review) => (&self.root, Some(&review.base)),
            None => (
                &self.local_branches.toplevel,
                (self.local_branches.head.as_ref()).filter(|_| self.local_branches.has_repo()),
            ),
        };
        let compared = commit
            .filter(|_| self.has_project())
            .map(|commit| ComparedCommitView {
                toplevel: toplevel.clone(),
                commit: commit.clone(),
                is_review: self.review.is_some(),
            });
        match compared {
            Some(compared) if self.compared_commit.get(&()) != Some(&compared) => {
                _ = self.compared_commit.insert((), compared, cx);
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
        if !self.has_project() {
            self.heading.remove(&(), cx);
            return;
        }
        let heading = match &self.review {
            Some(Review {
                label: Some(label), ..
            }) => BranchLabelView {
                branch: label.clone(),
                review: true,
                marks: Vec::new(),
            },
            review => BranchLabelView {
                branch: self.local_branches.current_branch.clone(),
                review: review.is_some(),
                marks: self.marks(),
            },
        };
        if self.heading.get(&()) != Some(&heading) {
            self.heading.insert((), heading, cx);
        }
    }

    /// Спрашивает текущую и локальные ветки проекта; в окне просмотра они не нужны.
    pub(super) fn ask_local_branches(&self, cx: &mut Cx<Self>) {
        if !self.has_project() || self.review.is_some() {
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
            let branches = system.git(&root, &LOCAL_BRANCHES_COMMAND, LOCAL_TIMEOUT);
            let git_dirs = git_dirs(system, &root);
            let exists = |path: &Path| system.stamp(path).is_ok_and(|stamp| stamp.is_some());
            let toplevel = match git_dirs.is_empty() {
                true => Err(String::new()),
                false => system.git(&root, &["rev-parse", "--show-toplevel"], LOCAL_TIMEOUT),
            };

            LocalBranches {
                current_branch: current_branch.unwrap_or_default().trim().to_owned(),
                locals: local_branches(&branches.unwrap_or_default()),
                operation: (git_dirs.first()).and_then(|git_dir| operation(git_dir, exists)),
                toplevel: toplevel.map_or_else(|_| root.clone(), |it| it.trim_end().into()),
                head: head.ok().map(|head| head.trim().to_owned()),
                main_branch: main_branch(system, &root),
                git_dirs,
            }
        });
        cx.query(query.in_slot(LOCAL_BRANCHES), VcsMsg::LocalBranches);
    }

    pub(super) fn local_branches_received(&mut self, branches: LocalBranches, cx: &mut Cx<Self>) {
        // Вопрос мог уйти до того, как окно узнало, что оно окно просмотра.
        if self.review.is_some() {
            return;
        }
        let repo_appeared = branches.has_repo() && !self.local_branches.has_repo();
        self.local_branches = branches;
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
        self.update_rows(true, cx);
        if self.local_branches.has_repo() {
            self.require_git(cx);
        }
        if repo_appeared {
            self.ask_statuses(cx);
            self.ask_shown_blame(cx);
        }
    }

    /// Состояния файлов могли смениться: спросить о них через `STATUS_DELAY`, если срок ещё не
    /// назначен.
    pub(super) fn schedule_statuses(&mut self, cx: &Cx<Self>) {
        if self.local_branches.has_repo() && self.review.is_none() {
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
        if !self.has_project() || self.review.is_some() {
            return;
        }
        self.status_request += 1;
        let (request, root) = (self.status_request, self.root.clone());
        let cache_key = format!("status {}", root.display());
        let query = Query::new(WorkQueue::Git, move |system| {
            let toplevel = system.git(&root, &["rev-parse", "--show-toplevel"], LOCAL_TIMEOUT);
            let outputs = toplevel.and_then(|toplevel| {
                Ok((toplevel, system.git(&root, &STATUS_COMMAND, LOCAL_TIMEOUT)?))
            });
            let output =
                outputs.map(|(toplevel, statuses)| format!("{}\0{statuses}", toplevel.trim_end()));

            GitOutput(output.ok())
        });
        let query = query
            .cached_for(DependsOn::Project, cache_key)
            .in_slot(STATUSES);
        cx.query(query, move |answer| VcsMsg::Statuses(request, answer));
    }

    pub(super) fn statuses_received(
        &mut self,
        request: u64,
        answer: Answer<GitOutput>,
        cx: &mut Cx<Self>,
    ) {
        if request != self.status_request || !self.has_project() {
            return;
        }
        let output = output_or_none(answer);
        // Git не ответил: известные состояния вернее пустых.
        if output.is_none()
            && self.local_branches.has_repo()
            && self.file_decorations.get(&ComponentId::Vcs).is_some()
        {
            return;
        }
        let output = output.unwrap_or_default();
        let (toplevel, records) = output.split_once('\0').unwrap_or_default();
        let entries = Arc::new(entries(records));
        let statuses = name_statuses(Path::new(toplevel), &entries);
        let statuses = Arc::new(GitStatuses::new(&self.root, statuses));
        self.publish_repository(Some(entries), cx);
        let decorations = FileDecorationsView::Git {
            root: self.root.clone(),
            statuses,
        };
        if self.file_decorations.get(&ComponentId::Vcs) != Some(&decorations) {
            self.file_decorations
                .insert(ComponentId::Vcs, decorations, cx);
        }
    }

    /// Публикует репозиторий с состояниями `entries`; без них остаются прежние. Пока состояний нет,
    /// вида нет: список изменений был бы пуст, а это неправда.
    fn publish_repository(&mut self, entries: Option<Arc<Vec<StatusEntry>>>, cx: &mut Cx<Self>) {
        let old = self.repository.get(&());
        let is_fresh = entries.is_some();
        let entries = entries.or_else(|| old.map(|old| Arc::clone(&old.entries)));
        let git_dir = self.local_branches.git_dirs.first();
        let (Some(entries), Some(git_dir)) = (entries, git_dir) else {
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
                for path in paths {
                    cx.invalidate_answers(WorkQueue::Git, Invalidation::File(path.clone()));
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
    }

    /// Git установлен: ветки спрашиваются заново, файлы сверяются с диском.
    pub(super) fn requirement_answered(
        &mut self,
        reply: Reply<RequirementAnswer>,
        cx: &mut Cx<Self>,
    ) {
        if !matches!(reply, Reply::Answered(RequirementAnswer::Installed)) {
            return;
        }
        self.git_requirement_asked = false;
        self.ask_local_branches(cx);
        self.recheck_everything(cx);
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
                cx.send(StatusMsg::Fail(Phrase::NotWatched(&error).to_string()));
            }
        }
    }
}
