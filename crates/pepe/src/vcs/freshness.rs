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

/// Что сейчас узнаётся о запросе на сервере. Два скачивания одного запроса сразу мешали бы друг
/// другу записать его ссылку, поэтому шаг всегда один.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Head,
    NewCommits,
    Refresh,
}

#[derive(Default)]
pub(super) struct Freshness {
    /// Когда спросить сервер; `None` - окно без фокуса, запроса нет или его уже спрашивают.
    pub(super) next_check: Option<Instant>,
    step: Option<Step>,
    /// Обновить запрос просил пользователь: ход и итог видны.
    is_refresh_asked: bool,
    /// Голова запроса, о которой уже сказано: второй раз о ней не говорят, даже если уведомление
    /// закрыли.
    announced_head: Option<String>,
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
        let Some(request) = self.opened_link() else {
            return;
        };
        self.freshness.step = Some(Step::Head);
        let (root, gitlab) = self.request_place(cx);
        let query = Query::new(WorkQueue::Programs, move |system| {
            system.request_head(Some(&root), &request, &gitlab)
        });
        cx.query(query.in_slot(HEAD), VcsMsg::RequestHeadReceived);
    }

    fn opened_link(&self) -> Option<MergeRequest> {
        parse_merge_request(&self.review()?.request.link)
    }

    /// Пришёл последний коммит запроса на сервере. Без связи проверка молча ждёт следующего срока.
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
                debug_log!("git", "запрос не проверен: {refusal:?}");

                return;
            }
            Answer::Failed => return,
        };
        if let Some(info) = &head.info {
            self.show_fresh_title(info, cx);
        }
        let opened_request = self.review().map(|review| review.request.clone());
        let Some((request, opened_request)) = self.opened_link().zip(opened_request) else {
            return;
        };
        let (repository, old_head) = (opened_request.repository, opened_request.head);
        if head.commit == old_head {
            // Новые коммиты с сервера убрали.
            return self.forget_new_commits(cx);
        }
        let is_announced = self.freshness.announced_head.as_ref() == Some(&head.commit);
        if is_announced || !self.focused {
            return;
        }
        self.freshness.step = Some(Step::NewCommits);
        self.freshness.next_check = None;
        let query = Query::new(WorkQueue::Git, move |system| {
            download_new_commits(system, (&repository, &request), head.info, &old_head)
        });
        cx.query(query.in_slot(NEW_COMMITS), VcsMsg::NewCommitsReceived);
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
        let new_commits = match answer {
            Answer::Cached(Ok(new_commits)) | Answer::Fresh(Ok(new_commits)) => new_commits,
            Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) => {
                debug_log!("git", "новые коммиты не скачаны: {error}");

                return;
            }
            Answer::Failed => return,
        };
        let NewCommits {
            request,
            count,
            last,
        } = new_commits;
        // Ссылка запроса на сервере отстаёт от ответа GitLab: скачанное бывает и прежним.
        let is_shown = |review: &super::Review| review.request.head == request.head;
        let is_announced = self.freshness.announced_head.as_ref() == Some(&request.head);
        if is_announced || self.review().is_none_or(is_shown) {
            return;
        }
        self.freshness.announced_head = Some(request.head);
        let number = request.number;
        let commits = Phrase::NewCommits { number, count };
        let text = Wording::from(commits).because(Phrase::CommitSubject(shown(last)));
        let notice = Notice::new(origin(UiText::RequestCommits), Tone::Plain, text);
        self.offer(notice, vec![Offer::RefreshRequest], cx);
    }

    /// Обновляет открытый запрос по просьбе пользователя. Начатое скачивание сначала кончается.
    pub(super) fn ask_refresh(&mut self, cx: &mut Cx<Self>) {
        if self.review().is_none() {
            return;
        }
        self.freshness.is_refresh_asked = true;
        self.withdraw(UiText::WorkViewing, cx);
        self.forget_new_commits(cx);
        let (label, rank) = (UiText::WorkViewing, WorkRank::Requested);
        match self.freshness.step {
            Some(Step::NewCommits) => cx.show_query(NEW_COMMITS, label, rank),
            Some(Step::Refresh) => cx.show_query(REFRESHED, label, rank),
            Some(Step::Head) | None => self.refresh_request(cx),
        }
    }

    /// Скачивает свежее состояние открытого запроса и показывает его.
    pub(super) fn refresh_request(&mut self, cx: &mut Cx<Self>) {
        let review = (self.review())
            .map(|review| (Arc::clone(&review.copy), review.request.repository.clone()));
        let Some(((copy, repository), request)) = review.zip(self.opened_link()) else {
            return;
        };
        cx.cancel(HEAD);
        self.freshness.step = Some(Step::Refresh);
        self.freshness.next_check = None;
        let (project, gitlab) = self.request_place(cx);
        let query = Query::new(WorkQueue::Git, move |system| {
            let info = system.request_info(&request, &gitlab, &|| {});
            let info = info.ok().flatten();

            system.refresh_request((&project, &repository), &request, info, &copy)
        });
        let query = match self.freshness.is_refresh_asked {
            true => query.shown(UiText::WorkViewing, WorkRank::Requested),
            false => query,
        };
        cx.query(query.in_slot(REFRESHED), VcsMsg::RequestRefreshed);
    }

    /// Пришло свежее состояние открытого запроса. Без связи остаётся прежнее, и об этом сказано,
    /// только если обновить просили.
    pub(super) fn request_refreshed(
        &mut self,
        answer: Answer<Result<PreparedRequest, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        self.freshness.step = None;
        self.schedule_check(cx);
        if (self.review()).is_some_and(|review| review.copy.take_new_dependencies()) {
            cx.send(ServersMsg::Restart);
        }
        let is_asked = std::mem::take(&mut self.freshness.is_refresh_asked);
        let result = match answer {
            Answer::Cached(result) | Answer::Fresh(result) => result,
            Answer::Failed => Err(UiText::InternalError.into()),
        };
        let fresh = match result {
            Ok(fresh) => fresh,
            Err(error) if is_asked => {
                return self.tell_request_refusal(error.of(UiText::RequestNotRefreshed), cx);
            }
            Err(_) => return,
        };
        let Some(old) = self.review().map(|review| review.request.clone()) else {
            return;
        };
        if old.link != fresh.link {
            return;
        }
        self.forget_new_commits(cx);
        self.remember_request(&fresh, cx);
        if is_asked && old == fresh {
            cx.tell(UiText::WorkViewing, Phrase::RequestIsFresh(fresh.number));
        }
        let new = fresh.head.clone();
        let closes_left_files = !is_asked && old.head != new;
        self.closes_left_files |= closes_left_files;
        if let Some(review) = self.review.get_mut(&(), cx) {
            review.request = fresh;
            review.is_read &= !closes_left_files;
        }
        self.files_replaced(old.head, new, cx);
        self.review_changed(cx);
    }

    /// О новых коммитах больше не сказано: показаны они сами или их не стало.
    pub(super) fn forget_new_commits(&mut self, cx: &mut Cx<Self>) {
        self.freshness.announced_head = None;
        self.withdraw(UiText::RequestCommits, cx);
    }

    /// Открывается другой запрос или проект: о прежнем больше не спрашивают.
    pub(super) fn forget_checks(&mut self, cx: &mut Cx<Self>) {
        for slot in [HEAD, NEW_COMMITS, REFRESHED] {
            cx.cancel(slot);
        }
        self.freshness = Freshness::default();
        (self.closes_left_files, self.awaited_file) = (false, None);
        self.forget_new_commits(cx);
    }
}
