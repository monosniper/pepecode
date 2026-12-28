//! Режим MR: запрос на слияние открыт вместо рабочей копии. Файлы проекта в нём - из каталога
//! кэша, куда запрос скачан, а рабочая копия не меняется и возвращается, когда запрос закроют.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_lib::{
    infra::process::LOCAL_TIMEOUT,
    vcs::{
        git::{MergeRequest, statuses},
        history::{commits_after_command, commits_with_totals},
        merge_requests::{
            GIT_NETWORK_TIMEOUT, PreparedRequest, RECENT_FILE, RequestInfo, plain_link, recent,
            recent_text, with_recent,
        },
        status::{line_totals, of_letter},
    },
};
use pepe_ui::{
    git_status::{GitStatus, GitStatuses},
    text::{UiText, t},
};

use super::{
    REVIEWED, Vcs,
    msg::{PanelView, ReviewContents, VcsMsg},
    view::{OpenedRequest, OpenedRequestView, ReviewedCommit, ReviewedFile},
};
use crate::{
    changes::msg::ChangesMsg,
    config::view::CurrentSettings,
    diffs::msg::ComparedFile,
    exec::{
        ComponentId, ComputeView, Cx, TrackingReader,
        view::WorkIndicator,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    files::view::FileDecorationsView,
    session::msg::SessionMsg,
    status::msg::StatusMsg,
    system::System,
    texts::msg::{JumpCause, OpenParams, TextsMsg},
};

pub(super) const PREPARED: RequestSlot = RequestSlot::new("prepared request");
const REFRESHED: RequestSlot = RequestSlot::new("refreshed request");
const RECENT: RequestSlot = RequestSlot::new("recent requests");
const SAVE_RECENT: RequestSlot = RequestSlot::new("requests-kept");

/// Открытый запрос.
pub(super) struct Review {
    pub(super) request: PreparedRequest,
    /// Проект, из которого запрос открыли.
    home: PathBuf,
    pub(super) files: Arc<Vec<ReviewedFile>>,
    pub(super) commits: Arc<Vec<ReviewedCommit>>,
}

impl Review {
    pub(super) fn new(request: PreparedRequest, home: PathBuf) -> Self {
        Review {
            request,
            home,
            files: Arc::default(),
            commits: Arc::default(),
        }
    }
}

impl ComputeView<OpenedRequest> for Review {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> OpenedRequestView {
        OpenedRequestView {
            number: self.request.number,
            info: self.request.info.clone(),
            home: self.home.clone(),
            worktree: self.request.worktree.clone(),
            files: Arc::clone(&self.files),
        }
    }
}

fn contents(system: &dyn System, root: &Path, base: &str) -> Result<ReviewContents, String> {
    // Каталог запроса бывает частичным клоном: недостающее git дочитывает с сервера.
    let diff = |format: &str| {
        let arguments = ["diff", "--no-renames", "-z", format, base, "HEAD"];

        system.git(root, &arguments, GIT_NETWORK_TIMEOUT)
    };
    let (names, totals) = (diff("--name-status")?, diff("--numstat")?);
    let totals: std::collections::BTreeMap<&str, (usize, usize)> =
        line_totals(&totals).into_iter().collect();
    let files = statuses(&names)
        .into_iter()
        .map(|(letter, path)| ReviewedFile {
            file: ComparedFile {
                path: path.to_owned(),
                original: None,
                status: of_letter(letter),
            },
            lines: totals.get(path).copied().unwrap_or_default(),
        });
    let command = commits_after_command(base);
    let command: Vec<&str> = command.iter().map(String::as_str).collect();
    let log = system.git(root, &command, GIT_NETWORK_TIMEOUT)?;
    let commits = commits_with_totals(&log).into_iter();
    let commits = commits.map(|(commit, lines)| ReviewedCommit { commit, lines });

    Ok(ReviewContents {
        files: files.collect(),
        commits: commits.collect(),
    })
}

impl Vcs {
    pub(super) fn review(&self) -> Option<&Review> {
        self.review.get(&())
    }

    pub(super) fn ask_recent_requests(&self, cx: &mut Cx<Self>) {
        let query = Query::new(WorkQueue::Reads, |system| {
            let text = system.read_state(Path::new(RECENT_FILE)).ok().flatten();

            recent(&String::from_utf8_lossy(&text.unwrap_or_default()))
        });
        cx.query(query.in_slot(RECENT), VcsMsg::RecentRequests);
    }

    /// Ставит запрос первым среди недавних. Файл мог дополнить другое окно, поэтому запрос
    /// добавляется к тому, что в нём сейчас, а непрочитанный файл остаётся прежним.
    fn remember_request(&mut self, request: &PreparedRequest, cx: &mut Cx<Self>) {
        self.recent_requests = with_recent(&self.recent_requests, request);
        let request = request.clone();
        let query = Query::new(WorkQueue::Writes, move |system| {
            system.update_state(Path::new(RECENT_FILE), &|content| {
                let known = recent(&String::from_utf8_lossy(content));

                recent_text(&with_recent(&known, &request)).into_bytes()
            });
        });
        cx.query(query.in_slot(SAVE_RECENT), |_| VcsMsg::RequestsKept);
    }

    /// Скачивает запрос: сначала название и ветки от GitLab, потом сам запрос. Токен отправляется
    /// только узлу, для которого записан.
    pub(super) fn download_request(&self, request: MergeRequest, cx: &mut Cx<Self>) {
        let link = plain_link(&request);
        let (_, gitlab) = self.request_place(cx);
        let query = Query::new(WorkQueue::Programs, move |system| {
            system.request_info(&request, &gitlab)
        });
        let query = self.with_wanted_indicator(&link, query);
        cx.query(query.in_slot(PREPARED), move |answer| {
            VcsMsg::RequestInfoReceived(link.clone(), answer)
        });
    }

    /// Пришли сведения GitLab: окошко показывает название, а запрос скачивается с ними. Без
    /// сведений он скачивается всё равно.
    pub(super) fn request_info_received(
        &mut self,
        link: String,
        answer: Answer<Result<Option<RequestInfo>, String>>,
        cx: &mut Cx<Self>,
    ) {
        let info = match answer {
            Answer::Cached(result) | Answer::Fresh(result) => result,
            Answer::Failed => Err(pepe_lib::infra::panics::internal_error().to_owned()),
        };
        let info = info.unwrap_or_else(|error| {
            pepe_lib::log!("GitLab не ответил о запросе {link}: {error}");

            None
        });
        if let Some(info) = &info {
            self.show_request_title(&link, &info.title, cx);
        }
        let Some(request) = pepe_lib::vcs::git::parse_merge_request(&link) else {
            return;
        };
        let (root, _) = self.request_place(cx);
        let query = Query::new(WorkQueue::Git, move |system| {
            system.prepare_request(Some(&root), &request, info)
        });
        let query = self.with_wanted_indicator(&link, query);
        cx.query(query.in_slot(PREPARED), VcsMsg::RequestPrepared);
    }

    /// Ход скачивания виден, только когда запрос ждут открыть.
    fn with_wanted_indicator<V>(&self, link: &str, query: Query<V>) -> Query<V> {
        match self.is_request_wanted(link) {
            true => query.indicator(WorkIndicator::PreparingReview),
            false => query,
        }
    }

    /// Проект, для которого скачивается запрос, и узел GitLab из настроек.
    fn request_place(&self, cx: &Cx<Self>) -> (PathBuf, String) {
        // Из открытого запроса другой берётся для того же проекта.
        let root = self
            .review()
            .map_or(&self.root, |review| &review.home)
            .clone();
        let gitlab = (cx.read::<CurrentSettings>(&()))
            .map_or_else(String::new, |it| it.settings.gitlab.clone());

        (root, gitlab)
    }

    /// Открывает скачанный запрос; о несохранённых правках проекта спросят.
    pub(super) fn open_request(&mut self, request: PreparedRequest, cx: &mut Cx<Self>) {
        self.remember_request(&request, cx);
        let home = self
            .review()
            .map_or(&self.root, |review| &review.home)
            .clone();
        let root = request.worktree.clone();
        // Запрос уже открыт: прежние файлы и коммиты видны, пока не прочитаны новые.
        if self.root == root
            && let Some(review) = self.review.get_mut(&(), cx)
        {
            review.request = request;
            return self.review_changed(cx);
        }
        self.pending_review = Some(Review::new(request, home));
        cx.send(SessionMsg::OpenReview(root));
    }

    /// Пока запрос открыт из кэша, на сервере могло появиться новое.
    pub(super) fn refresh_request(&self, cx: &mut Cx<Self>) {
        let link = self.review().map(|review| review.request.link.clone());
        let request = link.and_then(|link| pepe_lib::vcs::git::parse_merge_request(&link));
        if let Some(request) = request {
            let (root, gitlab) = self.request_place(cx);
            let query = Query::new(WorkQueue::Git, move |system| {
                let info = system.request_info(&request, &gitlab).ok().flatten();

                system.prepare_request(Some(&root), &request, info)
            });
            cx.query(query.in_slot(REFRESHED), VcsMsg::RequestRefreshed);
        }
    }

    /// Пришло свежее состояние открытого запроса. Без связи остаётся прежнее.
    pub(super) fn request_refreshed(
        &mut self,
        answer: Answer<Result<PreparedRequest, String>>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Cached(Ok(fresh)) | Answer::Fresh(Ok(fresh))) = answer else {
            return;
        };
        let is_open = |review: &Review| review.request.link == fresh.link;
        if !self.review().is_some_and(is_open) {
            return;
        }
        self.remember_request(&fresh, cx);
        if let Some(review) = self.review.get_mut(&(), cx) {
            review.request = fresh;
        }
        self.review_changed(cx);
    }

    /// Возвращает проект в рабочую копию.
    pub(super) fn close_request(&self, cx: &mut Cx<Self>) {
        if let Some(review) = self.review() {
            cx.send(SessionMsg::Open(review.home.clone()));
        }
    }

    /// Проект сменился: режим MR начинается вместе с каталогом запроса и кончается без него.
    pub(super) fn sync_review(&mut self, cx: &mut Cx<Self>) {
        let root = self.root.clone();
        let is_expected = |review: &mut Review| review.request.worktree == root;
        let review = self.pending_review.take_if(is_expected);
        self.request_panel.remove(&(), cx);
        self.request_tabs.remove(&(), cx);
        match review {
            Some(review) => {
                self.review.insert((), review, cx);
                self.has_unseen_review = true;
                self.refresh_request(cx);
            }
            None => _ = self.review.remove(&(), cx),
        }
    }

    /// Сменилась ревизия запроса: всё, что считалось от прежней, читается заново.
    pub(super) fn review_changed(&mut self, cx: &mut Cx<Self>) {
        self.publish_heading(cx);
        self.publish_compared_commit(cx);
        self.ask_review(cx);
    }

    /// Спрашивает git, что поменял запрос.
    pub(super) fn ask_review(&self, cx: &mut Cx<Self>) {
        let Some(review) = self.review() else {
            return;
        };
        let (root, base) = (self.root.clone(), review.request.base.clone());
        let query = Query::new(WorkQueue::Git, move |system| contents(system, &root, &base));
        cx.query(query.in_slot(REVIEWED), VcsMsg::Reviewed);
    }

    pub(super) fn review_received(
        &mut self,
        answer: Answer<Result<ReviewContents, String>>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Cached(Ok(contents)) | Answer::Fresh(Ok(contents))) = answer else {
            return cx.send(StatusMsg::Fail(t(UiText::ChangedFilesUnknown).into()));
        };
        let Some(review) = self.review.get_mut(&(), cx) else {
            return;
        };
        (review.files, review.commits) = (Arc::new(contents.files), Arc::new(contents.commits));
        let statuses =
            (review.files.iter()).map(|it| (self.root.join(&it.file.path), it.file.status));
        let decorations = FileDecorationsView::Git {
            root: self.root.clone(),
            statuses: Arc::new(GitStatuses::new(&self.root, statuses, HashSet::new())),
        };
        if self.file_decorations.get(&ComponentId::Vcs) != Some(&decorations) {
            self.file_decorations
                .insert(ComponentId::Vcs, decorations, cx);
        }
        self.publish_request_tabs(cx);
        self.update_panel_rows(cx);
        // Запрос только что открыли: видны его изменения и первый из файлов.
        if std::mem::take(&mut self.has_unseen_review) {
            self.show_request_panel(PanelView::Files, false, cx);
            self.open_neighbour_file(None, 1, cx);
        }
    }

    /// F7 на последнем изменении файла `path`: открывает следующий (`step` 1) или прошлый (-1)
    /// файл запроса; без `path` - первый.
    pub(super) fn open_neighbour_file(
        &mut self,
        path: Option<&Path>,
        step: isize,
        cx: &mut Cx<Self>,
    ) {
        let files = self.review().map(|review| Arc::clone(&review.files));
        let files = files.unwrap_or_default();
        let file_order = super::request_panel::file_order(&files);
        let current = path.and_then(|path| {
            let name = path.strip_prefix(&self.root).ok()?.to_string_lossy();

            file_order
                .iter()
                .position(|&index| files[index].file.path == name)
        });
        let count = file_order.len() as isize;
        let next = match current {
            Some(current) if count > 0 => (current as isize + step).rem_euclid(count) as usize,
            _ => 0,
        };
        if let Some(file) = file_order.get(next).map(|&index| files[index].clone()) {
            if file.file.status == GitStatus::Deleted {
                cx.send(ChangesMsg::NoTextToJump);
            }
            self.open_reviewed_file(&file, false, cx);
        }
    }

    /// Открывает файл запроса. Удалённого в каталоге запроса нет: его показывает "Сравнение".
    pub(super) fn open_reviewed_file(
        &self,
        file: &ReviewedFile,
        is_aside: bool,
        cx: &mut Cx<Self>,
    ) {
        if file.file.status == GitStatus::Deleted {
            let Some(review) = self.review() else {
                return;
            };
            let head = review
                .commits
                .last()
                .map(|it| it.commit.commit.hash.clone());

            return Self::compare_commits(
                (Some(review.request.base.clone()), head.unwrap_or_default()),
                Some(file.file.clone()),
                cx,
            );
        }
        cx.send(TextsMsg::Open {
            path: self.root.join(&file.file.path),
            at: None,
            params: OpenParams {
                in_other_pane: is_aside,
                show: true,
                cause: JumpCause::Jump,
                ..OpenParams::default()
            },
        });
    }
}

/// Каталог запроса на диске: git его ещё не удалил.
pub(super) fn is_cached(system: &dyn System, request: &PreparedRequest) -> bool {
    let git = request.worktree.join(".git");
    let exists = system.stamp(&git).is_ok_and(|stamp| stamp.is_some());
    let has_base = ["cat-file", "-e", &request.base];

    exists && (system.git(&request.worktree, &has_base, LOCAL_TIMEOUT)).is_ok()
}
