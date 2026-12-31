//! Режим MR: запрос на слияние открыт вместо рабочей копии. Файлы проекта в нём - из каталога
//! кэша, куда запрос скачан, а рабочая копия не меняется и возвращается, когда запрос закроют.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_lib::vcs::path::RepoPath;

use pepe_lib::vcs::objects::has_object;

use pepe_lib::vcs::git_statuses::GitStatuses;

use pepe_lib::{
    infra::{failure::Failure, process::LOCAL_TIMEOUT},
    vcs::{
        git::MergeRequest,
        merge_requests::{
            GIT_NETWORK_TIMEOUT, InfoRefusal, PreparedRequest, RECENT_FILE, RequestInfo,
            plain_link, recent, recent_text, with_recent,
        },
        queries,
    },
};
use pepe_ui::{
    draw::parts::{StatusPart, StatusSlot},
    git_status::GitStatus,
    text::{Phrase, UiText},
};

use super::{
    REVIEWED, Vcs,
    msg::{PanelView, ReviewContents, VcsMsg},
    offers::{Offer, origin},
    request_restore::LEFT_REQUEST,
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
    panes::view::ShownFiles,
    servers::msg::ServersMsg,
    session::{
        msg::{OpenedReview, SessionMsg},
        view::SavedReview,
    },
    status::{msg::Notice, view::StatusParts},
    system::{ReviewCopy, System},
    texts::{
        msg::{JumpCause, OpenParams, TextsMsg},
        view::Text,
    },
    unsaved_changes::{UnsavedChanges, msg::CanSwitchProject},
};

pub(super) const REQUEST_INFO: RequestSlot = RequestSlot::new("request info");
pub(super) const PREPARED: RequestSlot = RequestSlot::new("prepared request");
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
    pub(super) copy: Arc<ReviewCopy>,
    pub(super) files: Arc<Vec<ReviewedFile>>,
    pub(super) commits: Arc<Vec<ReviewedCommit>>,
    /// Файлы и коммиты прочитаны: пустой список - не ожидание.
    pub(super) is_read: bool,
    /// Файлы, которые запрос менял до обновления, начатого при открытии.
    left_files: BTreeSet<RepoPath>,
    /// Директории, свёрнутые в списке файлов; `None` - список ещё не показывали.
    pub(super) collapsed_folders: Option<BTreeSet<RepoPath>>,
}

impl Review {
    fn new(request: PreparedRequest, home: PathBuf, copy: Arc<ReviewCopy>) -> Self {
        Review {
            request,
            home,
            copy,
            files: Arc::default(),
            commits: Arc::default(),
            is_read: false,
            left_files: BTreeSet::new(),
            collapsed_folders: None,
        }
    }
}

impl Review {
    /// Свёрнута ли директория `folder` в списке файлов; корень не сворачивается.
    pub(super) fn is_collapsed(&self, folder: Option<&RepoPath>) -> bool {
        (self.collapsed_folders.as_ref().zip(folder))
            .is_some_and(|(folders, folder)| folders.contains(folder))
    }
}

impl ComputeView<StatusParts> for Review {
    /// Номер открытого запроса; если показанный файл он не меняет, это сказано рядом.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Vec<StatusPart> {
        let shown_files = views.read::<ShownFiles>(&());
        let active_path = shown_files.and_then(|shown_files| shown_files.active());
        let name = active_path.and_then(|path| RepoPath::of(&self.copy.worktree, path));
        let is_untouched =
            name.is_some_and(|name| !self.files.iter().any(|file| file.file.path == name));
        let number = self.request.number;
        let request = match is_untouched {
            true => Phrase::UntouchedInRequest(number),
            false => Phrase::RequestInStatus(number),
        };

        vec![StatusPart::new(StatusSlot::Request, request)]
    }
}

/// Запрос `request` в копии просмотра `root` для сеанса.
fn session_review(root: &Path, request: &PreparedRequest) -> OpenedReview {
    OpenedReview {
        root: root.to_owned(),
        link: request.link.clone(),
        head: request.head.clone(),
        base: request.base.clone(),
    }
}

impl ComputeView<OpenedRequest> for Review {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> OpenedRequestView {
        OpenedRequestView {
            number: self.request.number,
            info: self.request.info.clone(),
            home: self.home.clone(),
            worktree: self.copy.worktree.clone(),
            link: self.request.link.clone(),
            head: self.request.head.clone(),
            files: Arc::clone(&self.files),
            collapsed_folders: self.collapsed_folders.clone(),
        }
    }
}

/// Встанет ли запрос `request` на место открытого `review` в той же копии просмотра.
fn is_replaced(review: &Review, request: &PreparedRequest) -> bool {
    review.request.repository == request.repository && review.request.link != request.link
}

fn contents(system: &dyn System, root: &Path, base: &str) -> Result<ReviewContents, Failure> {
    // Каталог запроса бывает частичным клоном: недостающее git дочитывает с сервера.
    let changes = queries::changes_between(base, "HEAD");
    let changes = system.ask_git(root, &changes, GIT_NETWORK_TIMEOUT)?;
    let totals = queries::totals_between(base, "HEAD");
    let totals = system.ask_git(root, &totals, GIT_NETWORK_TIMEOUT)?;
    let files = changes.into_iter().map(|change| ReviewedFile {
        lines: totals.get(&change.path).copied().unwrap_or_default(),
        file: ComparedFile {
            path: change.path,
            original: None,
            status: change.status,
        },
    });
    let commits = system.ask_git(root, &queries::commits_after(base), GIT_NETWORK_TIMEOUT)?;
    let commits = commits.into_iter();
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
    pub(super) fn remember_request(&mut self, request: &PreparedRequest, cx: &mut Cx<Self>) {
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
            Answer::Failed => Err(InfoRefusal::Other(UiText::InternalError.into())),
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
    pub(super) fn request_place(&self, cx: &Cx<Self>) -> (PathBuf, String) {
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
        // Выбранный запрос важнее того, с которым окно закрыли.
        cx.cancel(LEFT_REQUEST);
        self.remember_request(&request, cx);
        if !(self.review()).is_some_and(|review| is_replaced(review, &request)) {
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
        self.withdraw(UiText::WorkViewing, cx);
        if self.review().is_some_and(|it| is_replaced(it, &request)) {
            cx.send(SessionMsg::LeaveReview);
        }
        self.laid_out_request = Some(request.clone());
        let holder = self.review().or(self.pending_review.as_ref());
        let current = holder.map(|review| Arc::clone(&review.copy));
        let (project, _) = self.request_place(cx);
        let laid_out = request.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            system.lay_out_request(&request, &project, current.clone())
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
        answer: Answer<Result<Arc<ReviewCopy>, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let result = match answer {
            Answer::Cached(result) | Answer::Fresh(result) => result,
            Answer::Failed => Err(UiText::InternalError.into()),
        };
        let copy = match result {
            Ok(copy) => copy,
            Err(error) => {
                self.tell_request_refusal(error.of(UiText::RequestNotOpened), cx);
                self.laid_out_request = None;
                cx.send(SessionMsg::KeepReview);

                return;
            }
        };
        // Другому каталогу серверы запускаются заново и так.
        if copy.take_new_dependencies() && self.root == copy.worktree {
            cx.send(ServersMsg::Restart);
        }
        if self.root == copy.worktree && self.review().is_some() {
            self.replace_request(request, cx);

            return cx.send(VcsMsg::RequestShown);
        }
        let home = self
            .review()
            .map_or(&self.root, |review| &review.home)
            .clone();
        let opened_review = session_review(&copy.worktree, &request);
        self.pending_review = Some(Review::new(request, home, copy));
        cx.send(SessionMsg::OpenReview(opened_review));
        cx.send(VcsMsg::RequestShown);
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
            cx.send(SessionMsg::ReplaceReview(session_review(
                &self.root, &request,
            )));
            self.forget_checks(cx);
            self.request_panel.remove(&(), cx);
            self.request_tabs.remove(&(), cx);
        } else {
            cx.send(SessionMsg::KeepReview);
        }
        self.forget_new_commits(cx);
        let new = request.head.clone();
        let Some(review) = self.review.get_mut(&(), cx) else {
            return;
        };
        let old = std::mem::replace(&mut review.request, request).head;
        // Тот же запрос открыт снова: прежние файлы и коммиты видны, пока не прочитаны новые.
        if is_unseen {
            (review.files, review.commits) = (Arc::default(), Arc::default());
            (review.is_read, review.collapsed_folders) = (false, None);
            review.left_files.clear();
        }
        self.files_replaced(old, new, cx);
        self.review_changed(cx);
        if is_unseen {
            self.refresh_request(cx);
        }
    }

    /// Файлы, которые различаются в прежней и новой голове запроса, сменились на диске.
    pub(super) fn files_replaced(&self, old: String, new: String, cx: &mut Cx<Self>) {
        if old != new {
            self.ask_head_changes((old, new), self.root.clone(), cx);
        }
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
        self.forget_checks(cx);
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
        answer: Answer<Result<ReviewContents, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Cached(Ok(contents)) | Answer::Fresh(Ok(contents))) = answer else {
            return cx.tell_failure(UiText::WorkViewing, UiText::ChangedFilesUnknown);
        };
        let Some(review) = self.review.get_mut(&(), cx) else {
            return;
        };
        let old_files = std::mem::replace(&mut review.files, Arc::new(contents.files));
        review.commits = Arc::new(contents.commits);
        review.is_read = true;
        if self.closes_left_files {
            review
                .left_files
                .extend(old_files.iter().map(|it| it.file.path.clone()));
        }
        let statuses = review
            .files
            .iter()
            .map(|it| (&it.file.path, it.file.status));
        let statuses = GitStatuses::default().with_repository(&self.root, statuses);
        let decorations = FileDecorationsView::Git {
            root: self.root.clone(),
            statuses: Arc::new(statuses),
        };
        if self.file_decorations.get(&ComponentId::Vcs) != Some(&decorations) {
            self.file_decorations
                .insert(ComponentId::Vcs, decorations, cx);
        }
        self.publish_request_tabs(cx);
        self.update_panel_rows(cx);
        self.show_opened_request(cx);
    }

    /// Запрос только что открыли: видно то, на чём его оставили, а если его не смотрели или вкладок
    /// не осталось - изменения и первый из файлов. Ждёт и ответа git, и сеанса.
    pub(super) fn show_opened_request(&mut self, cx: &mut Cx<Self>) {
        self.close_left_files(cx);
        let review = self.review().filter(|review| review.is_read);
        let saved_review = cx.read::<SavedReview>(&()).filter(|saved_review| {
            review.is_some_and(|review| review.request.link == saved_review.link)
        });
        let Some(saved_review) = saved_review.filter(|_| self.has_unseen_review).cloned() else {
            return;
        };
        self.has_unseen_review = false;
        if let Some(review) = self.review.get_mut(&(), cx) {
            review.collapsed_folders = saved_review.collapsed_folders;
        }
        if !saved_review.has_tabs {
            self.show_request_panel(PanelView::Files, false, cx);

            return self.open_neighbour_file(None, 1, cx);
        }
        if let Some(view) = saved_review.panel {
            let shown_name = saved_review.shown_path.as_deref();
            let shown_name = shown_name.and_then(|path| self.name_in_request(path));
            self.restore_request_panel(view, shown_name, cx);
        }
    }

    /// Имя файла `path` в запросе; `None` - он лежит вне копии просмотра.
    pub(super) fn name_in_request(&self, path: &Path) -> Option<RepoPath> {
        RepoPath::of(&self.root, path)
    }

    /// Запрос открыли прежним и сразу обновили: закрывает вкладки файлов, которых в нём больше нет.
    /// Ждёт и нового списка файлов, и вкладок сеанса.
    fn close_left_files(&mut self, cx: &mut Cx<Self>) {
        let review = self.review().filter(|review| review.is_read);
        let saved_review = cx.read::<SavedReview>(&());
        let Some((review, saved_review)) = review.zip(saved_review) else {
            return;
        };
        if !self.closes_left_files {
            return;
        }
        let known_files = review.left_files.iter();
        let known_files = known_files.filter_map(|name| name.on_disk(&self.root));
        let mut left_files: BTreeSet<PathBuf> = known_files.collect();
        left_files.extend(saved_review.changed_tabs.iter().cloned());
        for file in review.files.iter() {
            let Some(path) = file.file.path.on_disk(&self.root) else {
                continue;
            };
            match file.file.status {
                GitStatus::Deleted => _ = left_files.insert(path),
                _ => _ = left_files.remove(&path),
            }
        }
        self.closes_left_files = false;
        let paths = left_files.into_iter().collect();
        cx.send(TextsMsg::CloseDiscarding { paths });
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
            let name = self.name_in_request(path)?;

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
        let Some(path) = file.file.path.on_disk(&self.root) else {
            return cx.tell_failure(UiText::WorkViewing, UiText::NameNotWritable);
        };
        cx.send(TextsMsg::Open {
            path,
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

impl Vcs {
    /// Говорит, что с запросом не вышло. Отказ потерять правки или коммиты копии кончается командой,
    /// и её предлагают скопировать.
    pub(super) fn tell_request_refusal(&mut self, failure: Failure, cx: &mut Cx<Self>) {
        let words = failure.to_string();
        let command = words.find("git -C ").map(|start| words[start..].to_owned());
        let offers = command.map(Offer::CopyCommand).into_iter().collect();
        let notice = Notice::failure(origin(UiText::WorkViewing), failure);
        self.offer(
            notice.with_output_button(UiText::GitOutputButton),
            offers,
            cx,
        );
    }
}

/// Есть ли ещё коммиты запроса в его репозитории.
pub(super) fn is_cached(system: &dyn System, request: &PreparedRequest) -> bool {
    let has = |revision: &str| {
        let args = has_object(revision);

        system
            .git_query(&request.repository, &args, LOCAL_TIMEOUT)
            .is_ok()
    };
    let is_known = !request.repository.as_os_str().is_empty() && !request.head.is_empty();

    is_known && has(&request.base) && has(&request.head)
}
