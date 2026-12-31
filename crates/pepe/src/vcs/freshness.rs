//! Свежесть открытого запроса на слияние. Пока окно в фокусе, редактор время от времени спрашивает
//! сервер о последнем коммите запроса и скачивает новые коммиты, только когда он сменился. Показаны
//! они лишь по просьбе: файлы под читающим сами не меняются.

use std::{path::Path, sync::Arc, time::Instant};

use pepe_lib::{
    debug_log,
    infra::{failure::Failure, process::LOCAL_TIMEOUT},
    vcs::{
        git::{MergeRequest, parse_merge_request},
        history::{new_commits, new_commits_command},
        merge_requests::{InfoRefusal, PreparedRequest, RequestHead, RequestInfo},
    },
};
use pepe_ui::{
    draw::parts::Tone,
    text::{Phrase, UiText, Wording, shown},
};

use super::{
    Vcs,
    msg::{NewCommits, VcsMsg},
    offers::{Offer, origin},
    view::REQUEST_CHECK_INTERVAL,
};
use crate::{
    exec::{
        Cx,
        view::WorkRank,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    servers::msg::ServersMsg,
    status::msg::Notice,
    system::System,
};

const HEAD: RequestSlot = RequestSlot::new("request head");
const NEW_COMMITS: RequestSlot = RequestSlot::new("new commits");
const REFRESHED: RequestSlot = RequestSlot::new("refreshed request");
const DEPENDENCIES: RequestSlot = RequestSlot::new("request dependencies");

/// Что сейчас узнаётся о запросе на сервере. Два скачивания одного запроса сразу мешали бы друг
/// другу записать его ссылку, поэтому шаг всегда один.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Head,
    NewCommits,
    Refresh,
}

impl Step {
    fn slot(self) -> RequestSlot {
        match self {
            Step::Head => HEAD,
            Step::NewCommits => NEW_COMMITS,
            Step::Refresh => REFRESHED,
        }
    }
}

#[derive(Default)]
pub(super) struct Freshness {
    /// Когда спросить сервер; `None` - окно без фокуса, запроса нет или его уже спрашивают.
    pub(super) next_check: Option<Instant>,
    step: Option<Step>,
    /// Проверить запрос просил пользователь: итог проверки сказан, каким бы он ни был.
    is_check_asked: bool,
    /// Обновить запрос просили, пока скачивались коммиты: он обновится следом.
    is_refresh_asked: bool,
}

impl Freshness {
    /// Важность идущей проверки.
    fn check_rank(&self) -> WorkRank {
        match self.is_check_asked {
            true => WorkRank::Requested,
            false => WorkRank::Background,
        }
    }
}

/// Коммиты запроса, которые есть на сервере, но не показаны.
pub(super) struct UnseenCommits {
    /// Последний из них. О той же голове второй раз не говорят, даже если уведомление закрыли.
    head: String,
    /// Сколько их; ноль - прежние убрали или заменили.
    pub(super) count: usize,
}

/// Скачивает новые коммиты запроса в его репозиторий `repository`, не меняя копии просмотра, где он
/// стоит на `old_head`.
fn download_new_commits(
    system: &dyn System,
    (repository, request): (&Path, &MergeRequest),
    info: Option<RequestInfo>,
    old_head: &str,
) -> Result<NewCommits, Failure> {
    let request = system.prepare_request(Some(repository), request, info)?;
    let command = new_commits_command(&request.head, &request.base, old_head);
    let command: Vec<&str> = command.iter().map(String::as_str).collect();
    let commits = new_commits(&system.git(&request.repository, &command, LOCAL_TIMEOUT)?);
    let last = commits.first();

    Ok(NewCommits {
        count: commits.len(),
        last: last.map_or_else(String::new, |last| {
            format!("{}, {}", last.commit.author, last.date)
        }),
        request,
    })
}

impl Vcs {
    /// Назначает следующую проверку; без фокуса и без открытого запроса её нет.
    pub(super) fn schedule_check(&mut self, cx: &Cx<Self>) {
        let is_needed = self.focused && self.review().is_some() && self.freshness.step.is_none();
        self.freshness.next_check = is_needed.then(|| cx.now + REQUEST_CHECK_INTERVAL);
    }

    /// Спрашивает у сервера последний коммит открытого запроса, если о нём ещё не спрашивают.
    pub(super) fn check_request(&mut self, cx: &mut Cx<Self>) {
        self.freshness.next_check = None;
        if !self.focused || self.freshness.step.is_some() {
            return;
        }
        self.start_check(cx);
    }

    fn start_check(&mut self, cx: &mut Cx<Self>) {
        let Some(request) = self.opened_link() else {
            return;
        };
        self.freshness.next_check = None;
        self.freshness.step = Some(Step::Head);
        let (root, gitlab) = self.request_place(cx);
        let query = Query::new(WorkQueue::Programs, move |system| {
            system.request_head(Some(&root), &request, &gitlab)
        });
        let query = query
            .in_slot(HEAD)
            .shown(UiText::WorkCheckingRequest, self.freshness.check_rank());
        cx.query(query, VcsMsg::RequestHeadReceived);
    }

    fn opened_link(&self) -> Option<MergeRequest> {
        parse_merge_request(&self.review()?.request.link)
    }

    /// Проверка не удалась. Без просьбы она молча ждёт следующего срока.
    fn check_refused(&mut self, failure: Failure, cx: &mut Cx<Self>) {
        debug_log!("git", "запрос не проверен: {failure}");
        if std::mem::take(&mut self.freshness.is_check_asked) {
            cx.tell_failure(
                UiText::WorkCheckingRequest,
                failure.of(UiText::RequestNotRefreshed),
            );
        }
    }

    /// Проверка кончилась ничем: об этом сказано, только если её просили.
    fn nothing_new(&mut self, number: u64, cx: &mut Cx<Self>) {
        if std::mem::take(&mut self.freshness.is_check_asked) {
            cx.tell(UiText::WorkCheckingRequest, Phrase::RequestIsFresh(number));
            self.check_dependencies(cx);
        }
    }

    /// Обновить запрос просили, а голова прежняя: копия остаётся на ней, но ссылки на зависимости
    /// проекта сверяются, как при всяком обновлении.
    fn check_dependencies(&self, cx: &mut Cx<Self>) {
        let review = self.review();
        let Some((copy, request)) = review.map(|it| (Arc::clone(&it.copy), it.request.clone()))
        else {
            return;
        };
        let (project, _) = self.request_place(cx);
        let query = Query::new(WorkQueue::Git, move |system| {
            system.check_dependencies(&copy, &request, &project)
        });
        cx.query(query.in_slot(DEPENDENCIES), VcsMsg::DependenciesChecked);
    }

    /// Ссылки на зависимости сверены, а при неудаче остались прежними.
    pub(super) fn dependencies_checked(
        &self,
        answer: Answer<Result<(), Failure>>,
        cx: &mut Cx<Self>,
    ) {
        if let Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) = answer {
            debug_log!("git", "зависимости не сверены: {error}");
        }
        self.restart_after_new_links(cx);
    }

    /// Запускает серверы языков заново, если под ними сменились ссылки на зависимости.
    fn restart_after_new_links(&self, cx: &mut Cx<Self>) {
        if (self.review()).is_some_and(|review| review.copy.take_new_dependencies()) {
            cx.send(ServersMsg::Restart);
        }
    }

    /// Пришёл последний коммит запроса на сервере.
    pub(super) fn request_head_received(
        &mut self,
        answer: Answer<Result<RequestHead, InfoRefusal>>,
        cx: &mut Cx<Self>,
    ) {
        self.freshness.step = None;
        self.schedule_check(cx);
        let head = match answer {
            Answer::Cached(Ok(head)) | Answer::Fresh(Ok(head)) => head,
            Answer::Cached(Err(refusal)) | Answer::Fresh(Err(refusal)) => {
                let failure = match refusal {
                    InfoRefusal::NoAccess => UiText::RequestNoAccess.into(),
                    InfoRefusal::NoConnection => UiText::NoServerConnection.into(),
                    InfoRefusal::Other(failure) => failure,
                };

                return self.check_refused(failure, cx);
            }
            Answer::Failed => return self.check_refused(UiText::InternalError.into(), cx),
        };
        let Some((request, review)) = self.opened_link().zip(self.review()) else {
            return;
        };
        let shown_request = review.request.clone();
        let is_known = (review.unseen_commits.as_ref()).is_some_and(|it| it.head == head.commit);
        let is_same_head = head.commit == shown_request.head;
        let is_other_target =
            (head.info.as_ref()).is_some_and(|info| info.target != shown_request.info.target);
        let is_base_outdated =
            is_same_head && is_other_target && self.takes_fresh_base(&shown_request);
        if let Some(info) = head.info.as_ref().filter(|_| !is_base_outdated) {
            self.show_fresh_title(info, cx);
        }
        if is_same_head {
            // Новые коммиты с сервера убрали.
            self.forget_unseen_commits(cx);
            if !is_base_outdated {
                return self.nothing_new(shown_request.number, cx);
            }
        }
        if is_known || !(self.focused || self.freshness.is_check_asked) {
            self.freshness.is_check_asked = false;

            return;
        }
        self.freshness.step = Some(Step::NewCommits);
        self.freshness.next_check = None;
        let query = Query::new(WorkQueue::Git, move |system| {
            let repository = &shown_request.repository;

            download_new_commits(
                system,
                (repository, &request),
                head.info,
                &shown_request.head,
            )
        });
        let query = query
            .in_slot(NEW_COMMITS)
            .shown(UiText::WorkCheckingRequest, self.freshness.check_rank());
        cx.query(query, VcsMsg::NewCommitsReceived);
    }

    /// Считать ли изменения запроса `shown_request` от другой ветки, если её назвал сервер, а голова
    /// прежняя. Скачанный без ответа GitLab посчитан от основной ветки наугад, поэтому поправляется
    /// сам; ветку, которую сменили потом, показывает только просьба.
    fn takes_fresh_base(&self, shown_request: &PreparedRequest) -> bool {
        self.freshness.is_check_asked || shown_request.info.source.is_empty()
    }

    /// Название запроса на сервере сменили. Другая ветка, в которую он идёт, меняет и его файлы,
    /// поэтому она ждёт обновления.
    fn show_fresh_title(&mut self, info: &RequestInfo, cx: &mut Cx<Self>) {
        let Some(mut request) = self.review().map(|review| review.request.clone()) else {
            return;
        };
        let info = RequestInfo {
            target: request.info.target.clone(),
            ..info.clone()
        };
        if request.info == info {
            return;
        }
        request.info = info;
        self.remember_request(&request, cx);
        if let Some(review) = self.review.get_mut(&(), cx) {
            review.request = request;
        }
    }

    /// Новые коммиты скачаны: говорит о них, а открытый запрос остаётся прежним.
    pub(super) fn new_commits_received(
        &mut self,
        answer: Answer<Result<NewCommits, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        self.freshness.step = None;
        if self.freshness.is_refresh_asked {
            return self.refresh_request(cx);
        }
        self.schedule_check(cx);
        let NewCommits {
            request,
            count,
            last,
        } = match answer {
            Answer::Cached(Ok(new_commits)) | Answer::Fresh(Ok(new_commits)) => new_commits,
            Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) => {
                return self.check_refused(error, cx);
            }
            Answer::Failed => return self.check_refused(UiText::InternalError.into(), cx),
        };
        let Some(shown_request) = self.review().map(|review| review.request.clone()) else {
            return;
        };
        let number = request.number;
        // Ссылка запроса на сервере отстаёт от ответа GitLab: скачанное бывает и прежним.
        if request.head == shown_request.head {
            if request == shown_request || !self.takes_fresh_base(&shown_request) {
                return self.nothing_new(number, cx);
            }
            let is_asked = std::mem::take(&mut self.freshness.is_check_asked);
            self.show_fresh_request(request, cx);
            if is_asked {
                self.check_dependencies(cx);
            }

            return;
        }
        self.freshness.is_check_asked = false;
        let Some(review) = self.review.get_mut(&(), cx) else {
            return;
        };
        let head = request.head;
        if (review.unseen_commits.as_ref()).is_some_and(|it| it.head == head) {
            return;
        }
        review.unseen_commits = Some(UnseenCommits { head, count });
        let commits = Phrase::NewCommits { number, count };
        let text = Wording::from(commits).because(Phrase::CommitSubject(shown(last)));
        let notice = Notice::new(origin(UiText::RequestCommits), Tone::Plain, text);
        self.offer(notice, vec![Offer::RefreshRequest, Offer::KeepRequest], cx);
    }

    /// Пользователь просит свежее состояние запроса. Уже известные коммиты показываются, а если о
    /// них не известно, сервер спрашивают сразу. Начатое скачивание сначала кончается.
    pub(super) fn ask_refresh(&mut self, cx: &mut Cx<Self>) {
        let Some(review) = self.review() else {
            return;
        };
        let has_unseen_commits = review.unseen_commits.is_some();
        self.withdraw(UiText::WorkViewing, cx);
        match self.freshness.step {
            Some(Step::Refresh) => {}
            Some(Step::NewCommits) if has_unseen_commits => {
                self.freshness.is_refresh_asked = true;
                self.withdraw(UiText::RequestCommits, cx);
                cx.show_query(NEW_COMMITS, UiText::WorkViewing, WorkRank::Requested);
            }
            _ if has_unseen_commits => self.refresh_request(cx),
            step => {
                self.freshness.is_check_asked = true;
                let rank = self.freshness.check_rank();
                match step {
                    Some(step) => cx.show_query(step.slot(), UiText::WorkCheckingRequest, rank),
                    None => self.start_check(cx),
                }
            }
        }
    }

    /// Скачивает свежее состояние открытого запроса и показывает его.
    fn refresh_request(&mut self, cx: &mut Cx<Self>) {
        let review = (self.review())
            .map(|review| (Arc::clone(&review.copy), review.request.repository.clone()));
        let Some(((copy, repository), request)) = review.zip(self.opened_link()) else {
            return;
        };
        cx.cancel(HEAD);
        self.withdraw(UiText::RequestCommits, cx);
        self.freshness = Freshness {
            step: Some(Step::Refresh),
            ..Freshness::default()
        };
        let (project, gitlab) = self.request_place(cx);
        let query = Query::new(WorkQueue::Git, move |system| {
            let info = system.request_info(&request, &gitlab, &|| {});
            let info = info.ok().flatten();

            system.refresh_request((&project, &repository), &request, info, &copy)
        });
        let query = query
            .in_slot(REFRESHED)
            .shown(UiText::WorkViewing, WorkRank::Requested);
        cx.query(query, VcsMsg::RequestRefreshed);
    }

    /// Пришло свежее состояние открытого запроса. После отказа остаётся прежнее.
    pub(super) fn request_refreshed(
        &mut self,
        answer: Answer<Result<PreparedRequest, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        self.freshness.step = None;
        self.schedule_check(cx);
        self.restart_after_new_links(cx);
        let result = match answer {
            Answer::Cached(result) | Answer::Fresh(result) => result,
            Answer::Failed => Err(UiText::InternalError.into()),
        };
        let fresh = match result {
            Ok(fresh) => fresh,
            Err(error) => {
                return self.tell_request_refusal(error.of(UiText::RequestNotRefreshed), cx);
            }
        };
        let Some(old) = self.review().map(|review| review.request.clone()) else {
            return;
        };
        if old.link != fresh.link {
            return;
        }
        if old == fresh {
            cx.tell(UiText::WorkViewing, Phrase::RequestIsFresh(fresh.number));
        }
        self.show_fresh_request(fresh, cx);
    }

    /// Показывает свежее состояние `fresh` открытого запроса: копия просмотра уже на его голове.
    fn show_fresh_request(&mut self, fresh: PreparedRequest, cx: &mut Cx<Self>) {
        self.forget_unseen_commits(cx);
        self.remember_request(&fresh, cx);
        let new = fresh.head.clone();
        let Some(review) = self.review.get_mut(&(), cx) else {
            return;
        };
        let old = std::mem::replace(&mut review.request, fresh).head;
        self.files_replaced(old, new, cx);
        self.review_changed(cx);
    }

    /// Новых коммитов больше нет: показаны они сами или их не стало.
    fn forget_unseen_commits(&mut self, cx: &mut Cx<Self>) {
        if (self.review()).is_some_and(|review| review.unseen_commits.is_some())
            && let Some(review) = self.review.get_mut(&(), cx)
        {
            review.unseen_commits = None;
        }
        self.withdraw(UiText::RequestCommits, cx);
    }

    /// Открывается другой запрос или проект: о прежнем больше не спрашивают.
    pub(super) fn forget_checks(&mut self, cx: &mut Cx<Self>) {
        for slot in [HEAD, NEW_COMMITS, REFRESHED, DEPENDENCIES] {
            cx.cancel(slot);
        }
        self.freshness = Freshness::default();
        self.awaited_file = None;
        self.forget_unseen_commits(cx);
    }
}
