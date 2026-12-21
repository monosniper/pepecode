//! Проект, ветки, состояния файлов и слежка за `.git`.

use std::{path::PathBuf, sync::Arc};

use pepe_lib::{
    infra::process::LOCAL,
    vcs::{
        git,
        status::{STATUS, of_letter, parse},
    },
};
use pepe_ui::{git_status::GitStatuses, text::Text as Words};

use super::{
    HEADS, NEED, REVIEWED, Review, STATUS_DELAY, STATUSES, Vcs, heard,
    msg::{Heads, VcsMsg},
    view::HeadingView,
};
use crate::{
    disk::msg::DiskMsg,
    exec::{
        ComponentId, Cx, Reply,
        input::K,
        view::Project,
        work::{
            Answer, DependsOn, Invalidation, Query, SubscriptionSender, SubscriptionSource,
            WorkQueue,
        },
    },
    files::view::{NamePaintView, SegmentView},
    need::{
        Need,
        msg::{Answer as Needed, Purpose, Question},
    },
    system::{GitOutput, System, WatchEvent},
};

/// Слежка за каталогом `.git`.
struct GitWatch(PathBuf);

impl SubscriptionSource for GitWatch {
    type Item = WatchEvent;

    fn open(self, world: &dyn System, feed: SubscriptionSender<WatchEvent>) {
        world.watch(self.0, feed);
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
        self.origins.clear();
        self.repo(false, cx);
        self.watch = None;
        self.heads(cx);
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
        let query = Query::new(WorkQueue::Git, move |world| {
            let range = [
                "diff",
                "--relative",
                "--name-status",
                "--no-renames",
                "-z",
                &base,
                "HEAD",
            ];

            GitOutput(Some(world.git(&root, &range, LOCAL).unwrap_or_default()))
        });
        cx.query(query.in_slot(REVIEWED), VcsMsg::Reviewed);
    }

    pub(super) fn reviewed(&mut self, answer: Answer<GitOutput>, cx: &mut Cx<Self>) {
        let listed = heard(answer);
        let listed = git::statuses(&listed);
        if let Some(Review { label: Some(_), .. }) = &self.review {
            let segment = SegmentView {
                label: Words::Changes,
                count: listed.len(),
                act: K::GitReview,
            };
            if self.segment.get(&()) != Some(&segment) {
                self.segment.insert((), segment, cx);
            }
        }
        if std::mem::take(&mut self.listing) {
            let rows = (listed.iter())
                .map(|(status, file)| (format!("{status}  {file}"), self.root.join(file)));
            let rows = rows.collect();
            self.list_changes(rows, cx);
        }
        let statuses =
            (listed.iter()).map(|(status, file)| (self.root.join(file), of_letter(status)));
        let paint = NamePaintView::Git {
            root: self.root.clone(),
            statuses: Arc::new(GitStatuses::new(&self.root, statuses)),
        };
        if self.names.get(&ComponentId::Vcs) != Some(&paint) {
            self.names.insert(ComponentId::Vcs, paint, cx);
        }
    }

    /// Есть ли у проекта `.git`: без него ни состояний, ни авторов.
    fn repo(&mut self, repo: bool, cx: &mut Cx<Self>) {
        self.heads.repo = repo;
        if !self.has_project() {
            self.heads = Heads::default();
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
            }) => HeadingView {
                branch: label.clone(),
                review: true,
            },
            review => HeadingView {
                branch: self.heads.head.clone(),
                review: review.is_some(),
            },
        };
        if self.heading.get(&()) != Some(&heading) {
            self.heading.insert((), heading, cx);
        }
    }

    /// Текущая ветка и локальные ветки проекта; в окне просмотра их нет.
    pub(super) fn heads(&self, cx: &mut Cx<Self>) {
        if !self.has_project() || self.review.is_some() {
            return;
        }
        let root = self.root.clone();
        let query = Query::new(WorkQueue::Git, move |world| {
            let head = world.git(&root, &["symbolic-ref", "--short", "-q", "HEAD"], LOCAL);
            let locals = [
                "for-each-ref",
                "--sort=-committerdate",
                "--format=%(refname:short)",
                "refs/heads",
            ];
            let locals = world.git(&root, &locals, LOCAL).unwrap_or_default();
            let repo = world.stamp(&root.join(".git")).is_ok_and(|it| it.is_some());

            Heads {
                head: head.unwrap_or_default().trim().to_owned(),
                locals: locals.lines().map(str::to_owned).collect(),
                repo,
            }
        });
        cx.query(query.in_slot(HEADS), VcsMsg::Heads);
    }

    pub(super) fn headed(&mut self, heads: Heads, cx: &mut Cx<Self>) {
        // Окно просмотра о ветках не спрашивает: вопрос мог уйти до того, как оно это узнало.
        if self.review.is_some() {
            return;
        }
        let found = heads.repo && !self.heads.repo;
        self.heads = heads;
        if self.watch.is_some() != self.heads.repo {
            self.watch = self.heads.repo.then(|| {
                let git = self.root.join(".git");

                cx.subscribe(GitWatch(git), VcsMsg::Seen)
            });
        }
        self.publish_heading(cx);
        self.offer(true, cx);
        if self.heads.repo {
            self.need_git(cx);
        }
        if found {
            self.ask_statuses(cx);
            self.blame_shown(cx);
        }
    }

    /// Состояния файлов могли смениться: спросить через `STATUS_DELAY`, если не назначено.
    pub(super) fn status_soon(&mut self, cx: &Cx<Self>) {
        if self.heads.repo && self.review.is_none() {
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
        let query = Query::new(WorkQueue::Git, move |world| {
            let top = world.git(&root, &["rev-parse", "--show-toplevel"], LOCAL);
            let listed = top.and_then(|top| Ok((top, world.git(&root, &STATUS, LOCAL)?)));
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
        let statuses = Arc::new(GitStatuses::new(&self.root, parse(&heard(answer))));
        let paint = NamePaintView::Git {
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

    /// У проекта есть git: есть ли программа - вопрос `Need`, один раз на проект.
    fn need_git(&mut self, cx: &mut Cx<Self>) {
        if std::mem::replace(&mut self.need_asked, true) {
            return;
        }
        let question = Question::Programs {
            programs: vec!["git"],
            purpose: Purpose::Git,
        };
        cx.ask::<Need>(question, NEED, VcsMsg::Needed);
    }

    /// Git поставлен: вопрос снова возможен, ветки заново, всё на диске сверяется.
    pub(super) fn needed(&mut self, reply: Reply<Needed>, cx: &mut Cx<Self>) {
        if !matches!(reply, Reply::Answered(Needed::Installed)) {
            return;
        }
        self.need_asked = false;
        self.heads(cx);
        self.resync(cx);
    }

    /// Всё на диске могло смениться: свои ответы git устарели, остальные сверяют своё.
    pub(super) fn resync(&mut self, cx: &mut Cx<Self>) {
        self.outdate(&[], true, cx);
        cx.send(DiskMsg::Sweep);
    }

    /// Каталог `.git` сменился не нами: всё, что знает git, устарело.
    pub(super) fn seen(&mut self, watched: WatchEvent, cx: &mut Cx<Self>) {
        self.outdate(&[], true, cx);
        if matches!(watched, WatchEvent::EventsLost) {
            self.heads(cx);
        }
    }
}
