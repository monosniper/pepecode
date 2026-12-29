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
            GIT_NETWORK_TIMEOUT, InfoRefusal, PreparedRequest, RECENT_FILE, RequestInfo,
            plain_link, recent, recent_text, with_recent,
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
    toasts::{ToastAction, ToastNote, ToastState, ToastTopic},
    view::{OpenedRequest, OpenedRequestView, ReviewedCommit, ReviewedFile},
};
use crate::{
    changes::msg::ChangesMsg,
    config::view::CurrentSettings,
    diffs::msg::ComparedFile,
    exec::{
        ComponentId, ComputeView, Cx, Reply, TrackingReader,
        view::WorkRank,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    files::view::FileDecorationsView,
    session::msg::SessionMsg,
    status::msg::StatusMsg,
    system::{ReviewCopy, System},
    texts::{
        msg::{JumpCause, OpenParams, TextsMsg},
        view::Text,
    },
    unsaved_changes::{UnsavedChanges, msg::CanSwitchProject},
};

pub(super) const REQUEST_INFO: RequestSlot = RequestSlot::new("request info");
pub(super) const PREPARED: RequestSlot = RequestSlot::new("prepared request");
const REFRESHED: RequestSlot = RequestSlot::new("refreshed request");
const LEFT: RequestSlot = RequestSlot::new("left request");
pub(super) const LAID_OUT: RequestSlot = RequestSlot::new("laid out request");
const RECENT: RequestSlot = RequestSlot::new("recent requests");
const SAVE_RECENT: RequestSlot = RequestSlot::new("requests-kept");

/// Открытый запрос.
pub(super) struct Review {
    pub(super) request: PreparedRequest,
    /// Проект, из которого запрос открыли.
    home: PathBuf,
    /// Копия просмотра, где лежат его файлы: пока запрос открыт, другие окна её не берут.
    copy: Arc<ReviewCopy>,
    pub(super) files: Arc<Vec<ReviewedFile>>,
    pub(super) commits: Arc<Vec<ReviewedCommit>>,
}

impl Review {
    fn new(request: PreparedRequest, home: PathBuf, copy: Arc<ReviewCopy>) -> Self {
        Review {
            request,
            home,
            copy,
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
            worktree: self.copy.worktree.clone(),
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
            _ = system.update_state(Path::new(RECENT_FILE), &|content| {
                let known = recent(&String::from_utf8_lossy(content));

                recent_text(&with_recent(&known, &request)).into_bytes()
            });
        });
        cx.query(query.in_slot(SAVE_RECENT), |_| VcsMsg::RequestsKept);
    }

    /// Скачивает запрос: сначала название и ветки от GitLab, потом сам запрос. Токен отправляется
    /// только узлу, для которого записан.
    pub(super) fn download_request(&self, request: MergeRequest, cx: &mut Cx<Self>) {
        // Запрос по прежней ссылке больше не нужен: его отказ не относится к новой.
        cx.cancel(PREPARED);
        let link = plain_link(&request);
        let (_, gitlab) = self.request_place(cx);
        let query = Query::with_progress(WorkQueue::Programs, move |system, report, _| {
            system.request_info(&request, &gitlab, &|| report(0))
        });
        let asked_link = link.clone();
        cx.query_with_progress(
            query.in_slot(REQUEST_INFO),
            move |_| VcsMsg::RequestInfoAsked(asked_link.clone()),
            move |answer| VcsMsg::RequestInfoReceived(link.clone(), answer),
        );
    }

    /// Пришли сведения GitLab: окошко показывает название или отказ, а запрос скачивается с ними.
    /// Без сведений он скачивается всё равно.
    pub(super) fn request_info_received(
        &mut self,
        link: String,
        answer: Answer<Result<Option<RequestInfo>, InfoRefusal>>,
        cx: &mut Cx<Self>,
    ) {
        let info = match answer {
            Answer::Cached(result) | Answer::Fresh(result) => result,
            Answer::Failed => {
                let error = pepe_lib::infra::panics::internal_error().to_owned();

                Err(InfoRefusal::Other(error))
            }
        };
        if let Err(refusal) = &info {
            pepe_lib::log!("GitLab не ответил о запросе {link}: {refusal:?}");
        }
        self.show_request_title(&link, &info, cx);
        self.fetch_request(&link, info.ok().flatten(), cx);
    }

    /// Скачивает запрос по ссылке `link` со сведениями GitLab `info`, если он ещё не скачивается.
    /// Два скачивания одного запроса сразу мешали бы друг другу записать его ссылку.
    pub(super) fn fetch_request(
        &mut self,
        link: &str,
        info: Option<RequestInfo>,
        cx: &mut Cx<Self>,
    ) {
        let Some(request) = pepe_lib::vcs::git::parse_merge_request(link) else {
            return;
        };
        if !self.start_download(link, cx) {
            return;
        }
        let (root, _) = self.request_place(cx);
        let query = Query::new(WorkQueue::Git, move |system| {
            system.prepare_request(Some(&root), &request, info)
        });
        // Ход скачивания виден, только когда запрос ждут открыть.
        let query = match self.is_request_wanted(link) {
            true => query.shown(UiText::WorkViewing, WorkRank::Requested),
            false => query,
        };
        cx.query(query.in_slot(PREPARED), VcsMsg::RequestPrepared);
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

    /// Открывает скачанный запрос. Копия просмотра у репозитория одна: если в этом окне она уже
    /// показывает другой запрос, сначала спрашивают о правках в нём.
    pub(super) fn open_request(&mut self, request: PreparedRequest, cx: &mut Cx<Self>) {
        // Название спросит обновление открытого запроса.
        cx.cancel(REQUEST_INFO);
        self.remember_request(&request, cx);
        let is_replaced = |review: &Review| {
            review.request.repository == request.repository && review.request.link != request.link
        };
        if !self.review().is_some_and(is_replaced) {
            return self.lay_out_request(request, cx);
        }
        cx.ask::<UnsavedChanges>(CanSwitchProject, LEFT, move |reply| {
            VcsMsg::RequestLeft(request.clone(), reply)
        });
    }

    /// О правках в открытом запросе ответили; без согласия он остаётся.
    pub(super) fn request_left(
        &mut self,
        request: PreparedRequest,
        reply: Reply<bool>,
        cx: &mut Cx<Self>,
    ) {
        if !matches!(reply, Reply::Answered(true)) {
            return;
        }
        // От правок отказались, а файлы под ними сейчас сменятся.
        let is_dirty = |path: &&PathBuf| cx.read::<Text>(path).is_some_and(|text| text.is_dirty);
        let paths = cx.ids::<Text>().filter(is_dirty).cloned().collect();
        cx.send(TextsMsg::CloseDiscarding { paths });
        self.lay_out_request(request, cx);
    }

    /// Раскладывает запрос в копии просмотра: своей, если окно её уже занимает.
    pub(super) fn lay_out_request(&mut self, request: PreparedRequest, cx: &mut Cx<Self>) {
        self.close_toasts(ToastTopic::Request, cx);
        self.laid_out_request = Some(request.clone());
        let holder = self.review().or(self.pending_review.as_ref());
        let current = holder.map(|review| Arc::clone(&review.copy));
        let laid_out = request.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            system.lay_out_request(&request, current.clone())
        });
        let query = query
            .in_slot(LAID_OUT)
            .shown(UiText::WorkViewing, WorkRank::Requested);
        cx.query(query, move |answer| {
            VcsMsg::RequestLaidOut(laid_out.clone(), answer)
        });
    }

    /// Запрос разложен: показывает его вместо проекта или прежнего запроса.
    pub(super) fn request_laid_out(
        &mut self,
        request: PreparedRequest,
        answer: Answer<Result<Arc<ReviewCopy>, String>>,
        cx: &mut Cx<Self>,
    ) {
        let result = match answer {
            Answer::Cached(result) | Answer::Fresh(result) => result,
            Answer::Failed => Err(pepe_lib::infra::panics::internal_error().to_owned()),
        };
        let copy = match result {
            Ok(copy) => copy,
            Err(error) => {
                // Отказ сохранить правки или коммиты копии кончается командой.
                let command = error.find("git -C ").map(|start| error[start..].to_owned());
                let toast = ToastState {
                    actions: command.map(ToastAction::CopyCommand).into_iter().collect(),
                    note: ToastNote::Text(error),
                    ..ToastState::failure(ToastTopic::Request, UiText::RequestNotOpened)
                };

                self.show_toast(toast, cx);
                self.laid_out_request = None;

                return;
            }
        };
        if self.root == copy.worktree && self.review().is_some() {
            self.replace_request(request, cx);
            self.laid_out_request = None;

            return;
        }
        let home = self
            .review()
            .map_or(&self.root, |review| &review.home)
            .clone();
        let root = copy.worktree.clone();
        self.pending_review = Some(Review::new(request, home, copy));
        cx.send(SessionMsg::OpenReview(root));
        self.laid_out_request = None;
    }

    /// Копия, открытая в этом окне, переключена на `request`: файлы на диске уже его.
    fn replace_request(&mut self, request: PreparedRequest, cx: &mut Cx<Self>) {
        let is_other = |review: &Review| review.request.link != request.link;
        // Признак ставится первым: после паники посреди замены она повторяется целиком.
        self.has_unseen_review |= self.review().is_some_and(is_other);
        let is_unseen = self.has_unseen_review;
        if is_unseen {
            let paths = cx.ids::<Text>().cloned().collect();
            cx.send(TextsMsg::CloseDiscarding { paths });
            cx.cancel(REFRESHED);
            self.request_panel.remove(&(), cx);
            self.request_tabs.remove(&(), cx);
        }
        let new = request.head.clone();
        let Some(review) = self.review.get_mut(&(), cx) else {
            return;
        };
        let old = std::mem::replace(&mut review.request, request).head;
        // Тот же запрос открыт снова: прежние файлы и коммиты видны, пока не прочитаны новые.
        if is_unseen {
            (review.files, review.commits) = (Arc::default(), Arc::default());
        }
        self.files_replaced(old, new, cx);
        self.review_changed(cx);
        if is_unseen {
            self.refresh_request(cx);
        }
    }

    /// Файлы, которые различаются в прежней и новой голове запроса, сменились на диске.
    fn files_replaced(&self, old: String, new: String, cx: &mut Cx<Self>) {
        if old != new {
            self.ask_head_changes((old, new), self.root.clone(), cx);
        }
    }

    /// Пока запрос открыт из кэша, на сервере могло появиться новое.
    pub(super) fn refresh_request(&self, cx: &mut Cx<Self>) {
        let Some(review) = self.review() else {
            return;
        };
        let copy = Arc::clone(&review.copy);
        if let Some(request) = pepe_lib::vcs::git::parse_merge_request(&review.request.link) {
            let (root, gitlab) = self.request_place(cx);
            let query = Query::new(WorkQueue::Git, move |system| {
                let info = system.request_info(&request, &gitlab, &|| {});
                let info = info.ok().flatten();

                system.refresh_request(Some(&root), &request, info, &copy)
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
            let new = fresh.head.clone();
            let old = std::mem::replace(&mut review.request, fresh);
            self.files_replaced(old.head, new, cx);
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
        let is_expected = |review: &mut Review| review.copy.worktree == root;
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

/// Есть ли ещё коммиты запроса в его репозитории.
pub(super) fn is_cached(system: &dyn System, request: &PreparedRequest) -> bool {
    let has = |revision: &str| {
        let arguments = ["cat-file", "-e", revision];

        system
            .git(&request.repository, &arguments, LOCAL_TIMEOUT)
            .is_ok()
    };
    let is_known = !request.repository.as_os_str().is_empty() && !request.head.is_empty();

    is_known && has(&request.base) && has(&request.head)
}
