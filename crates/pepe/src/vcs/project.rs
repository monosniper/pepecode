//! Проект, ветки, состояния файлов и слежка за `.git`.

use std::{path::PathBuf, sync::Arc};

use pepe_lib::{
    infra::process::LOCAL_TIMEOUT,
    vcs::{
        git,
        status::{STATUS_COMMAND, of_letter, parse},
    },
};
use pepe_ui::{git_status::GitStatuses, text::UiText};

use super::{
    LOCAL_BRANCHES, REQUIREMENT_REQUEST, REVIEWED, Review, STATUS_DELAY, STATUSES, Vcs,
    msg::{LocalBranches, VcsMsg},
    output_or_empty,
    view::BranchLabelView,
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
    system::{GitOutput, System, WatchEvent},
};

/// Слежка за каталогом `.git`.
struct GitWatch(PathBuf);

impl SubscriptionSource for GitWatch {
    type Item = WatchEvent;

    fn open(self, system: &dyn System, feed: SubscriptionSender<WatchEvent>) {
        system.watch(self.0, feed);
    }
}

/// Проект, ветки, состояния файлов.
impl Vcs {
    pub(super) fn has_project(&self) -> bool {
        !self.root.as_os_str().is_empty()
    }

    /// Открыт проект: другой корень - ветки, состояния и слежка заново, вопрос о git снова
    /// возможен.
    pub(super) fn project(&mut self, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&()).cloned().unwrap_or_default();
        if root == self.root {
            return;
        }
        self.root = root;
        self.need_asked = false;
        self.branches.remove(&(), cx);
        self.changes.remove(&(), cx);
        self.remote_branches.clear();
        self.repo(false, cx);
        self.watch = None;
        self.ask_local_branches(cx);
        self.review_files(cx);
    }

    /// Файлы, изменённые от ревизии просмотра: их имена красятся по состоянию.
    pub(super) fn review_files(&mut self, cx: &mut Cx<Self>) {
        let Some(Review { base, .. }) = &self.review else {
            return;
        };
        if !self.has_project() {
            return;
        }
        let (root, base) = (self.root.clone(), base.clone());
        let query = Query::new(WorkQueue::Git, move |system| {
            let range = [
                "diff",
                "--relative",
                "--name-status",
                "--no-renames",
                "-z",
                &base,
                "HEAD",
            ];

            GitOutput(Some(
                system.git(&root, &range, LOCAL_TIMEOUT).unwrap_or_default(),
            ))
        });
        cx.query(query.in_slot(REVIEWED), VcsMsg::ChangedFilesListed);
    }

    pub(super) fn reviewed(&mut self, answer: Answer<GitOutput>, cx: &mut Cx<Self>) {
        let listed = output_or_empty(answer);
        let listed = git::statuses(&listed);
        if let Some(Review { label: Some(_), .. }) = &self.review {
            let segment = PanelTabView {
                label: UiText::Changes,
                count: listed.len(),
                act: KeyAction::GitReview,
            };
            if self.segment.get(&()) != Some(&segment) {
                self.segment.insert((), segment, cx);
            }
        }
        if std::mem::take(&mut self.show_list_pending) {
            let rows = (listed.iter())
                .map(|(status, file)| (format!("{status}  {file}"), self.root.join(file)));
            let rows = rows.collect();
            self.list_changes(rows, cx);
        }
        let statuses =
            (listed.iter()).map(|(status, file)| (self.root.join(file), of_letter(status)));
        let paint = FileDecorationsView::Git {
            root: self.root.clone(),
            statuses: Arc::new(GitStatuses::new(&self.root, statuses)),
        };
        if self.names.get(&ComponentId::Vcs) != Some(&paint) {
            self.names.insert(ComponentId::Vcs, paint, cx);
        }
    }

    /// Есть ли у проекта `.git`: без него ни состояний, ни авторов.
    fn repo(&mut self, repo: bool, cx: &mut Cx<Self>) {
        self.local_branches.has_repo = repo;
        if !self.has_project() {
            self.local_branches = LocalBranches::default();
            self.names.remove(&ComponentId::Vcs, cx);
        }
        self.publish_heading(cx);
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
            },
            review => BranchLabelView {
                branch: self.local_branches.current_branch.clone(),
                review: review.is_some(),
            },
        };
        if self.heading.get(&()) != Some(&heading) {
            self.heading.insert((), heading, cx);
        }
    }

    /// Текущая ветка и локальные ветки проекта; в окне просмотра их нет.
    pub(super) fn ask_local_branches(&self, cx: &mut Cx<Self>) {
        if !self.has_project() || self.review.is_some() {
            return;
        }
        let root = self.root.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            let head = system.git(
                &root,
                &["symbolic-ref", "--short", "-q", "HEAD"],
                LOCAL_TIMEOUT,
            );
            let locals = [
                "for-each-ref",
                "--sort=-committerdate",
                "--format=%(refname:short)",
                "refs/heads",
            ];
            let locals = system
                .git(&root, &locals, LOCAL_TIMEOUT)
                .unwrap_or_default();
            let repo = system
                .stamp(&root.join(".git"))
                .is_ok_and(|it| it.is_some());

            LocalBranches {
                current_branch: head.unwrap_or_default().trim().to_owned(),
                locals: locals.lines().map(str::to_owned).collect(),
                has_repo: repo,
            }
        });
        cx.query(query.in_slot(LOCAL_BRANCHES), VcsMsg::LocalBranches);
    }

    pub(super) fn local_branches_received(&mut self, heads: LocalBranches, cx: &mut Cx<Self>) {
        // Окно просмотра о ветках не спрашивает: вопрос мог уйти до того, как оно это узнало.
        if self.review.is_some() {
            return;
        }
        let found = heads.has_repo && !self.local_branches.has_repo;
        self.local_branches = heads;
        if self.watch.is_some() != self.local_branches.has_repo {
            self.watch = self.local_branches.has_repo.then(|| {
                let git = self.root.join(".git");

                cx.subscribe(GitWatch(git), VcsMsg::GitDirChanged)
            });
        }
        self.publish_heading(cx);
        self.update_rows(true, cx);
        if self.local_branches.has_repo {
            self.need_git(cx);
        }
        if found {
            self.ask_statuses(cx);
            self.blame_shown(cx);
        }
    }

    /// Состояния файлов могли смениться: спросить через `STATUS_DELAY`, если не назначено.
    pub(super) fn status_soon(&mut self, cx: &Cx<Self>) {
        if self.local_branches.has_repo && self.review.is_none() {
            self.status_due.get_or_insert(cx.now + STATUS_DELAY);
        }
    }

    /// Состояния файлов проекта: сохранённые - сразу, свежие - следом.
    pub(super) fn ask_statuses(&mut self, cx: &mut Cx<Self>) {
        self.status_due = None;
        if !self.has_project() || self.review.is_some() {
            return;
        }
        self.status_asked += 1;
        let (asked, root) = (self.status_asked, self.root.clone());
        let question = format!("status {}", root.display());
        let query = Query::new(WorkQueue::Git, move |system| {
            let top = system.git(&root, &["rev-parse", "--show-toplevel"], LOCAL_TIMEOUT);
            let listed =
                top.and_then(|top| Ok((top, system.git(&root, &STATUS_COMMAND, LOCAL_TIMEOUT)?)));
            let said = listed.map(|(top, listed)| format!("{}\0{listed}", top.trim_end()));

            GitOutput(Some(said.unwrap_or_default()))
        });
        let query = query
            .cached_for(DependsOn::Project, question)
            .in_slot(STATUSES);
        cx.query(query, move |answer| VcsMsg::Statuses(asked, answer));
    }

    pub(super) fn statuses(&mut self, asked: u64, answer: Answer<GitOutput>, cx: &mut Cx<Self>) {
        if asked != self.status_asked || !self.has_project() {
            return;
        }
        let statuses = Arc::new(GitStatuses::new(
            &self.root,
            parse(&output_or_empty(answer)),
        ));
        let paint = FileDecorationsView::Git {
            root: self.root.clone(),
            statuses,
        };
        if self.names.get(&ComponentId::Vcs) != Some(&paint) {
            self.names.insert(ComponentId::Vcs, paint, cx);
        }
    }

    /// Ответы git о путях `paths` устарели; `all` - обо всём, и сам git.
    pub(super) fn outdate(&mut self, paths: &[PathBuf], all: bool, cx: &mut Cx<Self>) {
        match all {
            true => cx.invalidate_answers(WorkQueue::Git, Invalidation::All),
            false => {
                for path in paths {
                    cx.invalidate_answers(WorkQueue::Git, Invalidation::File(path.clone()));
                }
            }
        }
        self.status_soon(cx);
    }

    /// У проекта есть git: есть ли программа - вопрос `Requirements`, один раз на проект.
    fn need_git(&mut self, cx: &mut Cx<Self>) {
        if std::mem::replace(&mut self.need_asked, true) {
            return;
        }
        let question = RequirementQuestion::Programs {
            programs: vec!["git"],
            purpose: Purpose::Git,
        };
        cx.ask::<Requirements>(question, REQUIREMENT_REQUEST, VcsMsg::RequirementAnswered);
    }

    /// Git поставлен: вопрос снова возможен, ветки заново, файлы проверяются на диске.
    pub(super) fn needed(&mut self, reply: Reply<RequirementAnswer>, cx: &mut Cx<Self>) {
        if !matches!(reply, Reply::Answered(RequirementAnswer::Installed)) {
            return;
        }
        self.need_asked = false;
        self.ask_local_branches(cx);
        self.recheck_everything(cx);
    }

    /// Всё на диске могло смениться: свои ответы git устарели, остальные проверяют своё.
    pub(super) fn recheck_everything(&mut self, cx: &mut Cx<Self>) {
        self.outdate(&[], true, cx);
        cx.send(DiskMsg::CheckEverything);
    }

    /// Каталог `.git` сменился не нами: всё, что знает git, устарело.
    pub(super) fn git_dir_changed(&mut self, watched: WatchEvent, cx: &mut Cx<Self>) {
        self.outdate(&[], true, cx);
        if matches!(watched, WatchEvent::EventsLost) {
            self.ask_local_branches(cx);
        }
    }
}
