//! Запрос на слияние, с которым закрыли окно: при следующем запуске он открывается вместо проекта.
//! Сначала у сервера спрашивают, не закрыли ли его; без связи и без токена он открывается из кэша.

use std::path::Path;

use pepe_lib::{
    debug_log,
    vcs::{
        git::{MergeRequest, parse_merge_request},
        merge_requests::{PreparedRequest, RECENT_FILE, plain_link, recent},
    },
};
use pepe_ui::text::{Phrase, UiText};

use super::{
    Vcs,
    msg::{LeftRequest, VcsMsg},
    review::{is_cached, refusal_toast},
};
use crate::{
    exec::{
        Cx,
        view::WorkRank,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    session::msg::SessionMsg,
    status::msg::StatusMsg,
    system::System,
};

pub(super) const LEFT_REQUEST: RequestSlot = RequestSlot::new("left request at start");

/// Узнаёт, не закрыт ли запрос и есть ли он ещё в кэше.
fn check(system: &dyn System, request: &MergeRequest, gitlab: &str) -> LeftRequest {
    match system.is_request_closed(request, gitlab) {
        Ok(Some(true)) => return LeftRequest::Closed,
        Ok(_) => {}
        Err(refusal) => debug_log!("git", "не узнать, закрыт ли запрос: {refusal:?}"),
    }
    let known = system.read_state(Path::new(RECENT_FILE)).ok().flatten();
    let known = recent(&String::from_utf8_lossy(&known.unwrap_or_default()));
    let link = plain_link(request);

    match known.into_iter().find(|it| it.link == link) {
        Some(known) if is_cached(system, &known) => LeftRequest::Cached(known),
        known => LeftRequest::Lost(known.map(|it| it.info)),
    }
}

impl Vcs {
    /// Открывает запрос по ссылке `link` вместо только что открытого проекта.
    pub(super) fn restore_request(&self, link: &str, cx: &mut Cx<Self>) {
        let request = parse_merge_request(link).filter(|_| self.review().is_none());
        let Some(request) = request else {
            return cx.send(SessionMsg::KeepReview);
        };
        let (_, gitlab) = self.request_place(cx);
        let checked_request = request.clone();
        let query = Query::new(WorkQueue::Programs, move |system| {
            check(system, &checked_request, &gitlab)
        });
        let query = query
            .in_slot(LEFT_REQUEST)
            .shown(UiText::WorkViewing, WorkRank::Requested);
        cx.query(query, move |answer| {
            VcsMsg::LeftRequestChecked(request.clone(), answer)
        });
    }

    /// Закрытый запрос не открывается, а пропавший из кэша скачивается снова.
    pub(super) fn left_request_checked(
        &mut self,
        request: MergeRequest,
        answer: Answer<LeftRequest>,
        cx: &mut Cx<Self>,
    ) {
        let info = match answer {
            Answer::Cached(LeftRequest::Closed) | Answer::Fresh(LeftRequest::Closed) => {
                let message = Phrase::RequestClosed(request.number).to_string();
                cx.send(StatusMsg::Show(message));

                return cx.send(SessionMsg::KeepReview);
            }
            Answer::Cached(LeftRequest::Cached(request))
            | Answer::Fresh(LeftRequest::Cached(request)) => return self.open_request(request, cx),
            Answer::Cached(LeftRequest::Lost(info)) | Answer::Fresh(LeftRequest::Lost(info)) => {
                info
            }
            Answer::Failed => None,
        };
        let (root, _) = self.request_place(cx);
        let query = Query::new(WorkQueue::Git, move |system| {
            system.prepare_request(Some(&root), &request, info)
        });
        let query = query
            .in_slot(LEFT_REQUEST)
            .shown(UiText::WorkViewing, WorkRank::Requested);
        cx.query(query, VcsMsg::LeftRequestPrepared);
    }

    pub(super) fn left_request_prepared(
        &mut self,
        answer: Answer<Result<PreparedRequest, String>>,
        cx: &mut Cx<Self>,
    ) {
        let error = match answer {
            Answer::Cached(Ok(request)) | Answer::Fresh(Ok(request)) => {
                return self.open_request(request, cx);
            }
            Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) => error,
            Answer::Failed => pepe_lib::infra::panics::internal_error().to_owned(),
        };
        self.show_toast(refusal_toast(UiText::RequestNotOpened, error), cx);
        cx.send(SessionMsg::KeepReview);
    }
}
