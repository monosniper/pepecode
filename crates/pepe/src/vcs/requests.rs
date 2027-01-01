//! Окошко "Открыть MR": ссылка на любой запрос или номер из недавних. Новая ссылка скачивается
//! сразу, скачанный раньше запрос открывается из кэша.

use std::time::Instant;

use pepe_lib::{
    infra::failure::Failure,
    vcs::{
        git::parse_merge_request,
        merge_requests::{InfoRefusal, PreparedRequest, RequestInfo, plain_link},
        remote::{RemoteRefusal, refusal},
    },
};
use pepe_ui::{
    draw::{
        DrawList, FieldLayout, Fonts, Icon, Scale, UiStyle,
        parts::{
            Painter, RequestAside, RequestRow, RequestsLayout, RequestsSpot, RequestsView,
            request_row_edges, request_row_height,
        },
    },
    keys::Mods,
    text::{Phrase, UiText, shown, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Vcs,
    msg::VcsMsg,
    review::{PREPARED, REQUEST_INFO, is_cached},
    title_anchor::{TitleAnchor, title_anchor},
};
use crate::{
    exec::{
        ComponentId, ComputeView, Cx, TrackingReader, ViewReader,
        input::{Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction, PointerCapture},
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, HeldModifiers, KeyHandling, Place,
            PlaceView, Point, Rect, WorkRank,
        },
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    layout::view::WINDOW_BACKGROUND,
    settings_screen::msg::SettingsScreenMsg,
    status::view::{next_spinner_frame, spinner_frame},
    system::ClipboardRead,
    widget::{
        concat_actions,
        field::{self, Field, FieldOutcome},
        list::{List, Rows},
        with_measuring_pen,
    },
};

pub(super) const REQUESTS_AREA: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::Requests,
};

const CACHED: RequestSlot = RequestSlot::new("cached request");

const OWN_ACTIONS: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::GitReview,
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListAccept,
];
const ACTIONS: &[KeyAction] =
    &concat_actions::<{ OWN_ACTIONS.len() + field::ACTS.len() }>(&[OWN_ACTIONS, field::ACTS]);

/// Почему запрос не открыть.
#[derive(Clone, Debug, PartialEq)]
enum Refusal {
    NoAccess,
    NoConnection,
    NotFound,
    /// Среди недавних нет запроса с таким номером.
    UnknownNumber(String),
    /// Набранное - не ссылка и не номер.
    NotALink,
    Other(String),
}

impl Refusal {
    fn of(error: &str) -> Self {
        match refusal(error) {
            _ if error.contains("couldn't find remote ref") => Refusal::NotFound,
            RemoteRefusal::NoAccess => Refusal::NoAccess,
            RemoteRefusal::NoConnection => Refusal::NoConnection,
            _ => Refusal::Other(error.lines().last().unwrap_or_default().to_owned()),
        }
    }

    fn view(&self) -> (Icon, String) {
        match self {
            Refusal::NoAccess => (Icon::Lock, t(UiText::NoSshAccess).into()),
            Refusal::NoConnection => (Icon::CloudOff, t(UiText::NoServerConnection).into()),
            Refusal::NotFound => (Icon::Error, t(UiText::RequestNotFound).into()),
            Refusal::UnknownNumber(number) => (
                Icon::Error,
                Phrase::NoRecentRequest(shown(number)).to_string(),
            ),
            Refusal::NotALink => (Icon::Error, t(UiText::PasteRequestLink).into()),
            Refusal::Other(error) => (Icon::Error, error.clone()),
        }
    }
}

/// Что известно о названии запроса.
enum RequestTitle {
    /// GitLab не спрошен, и без токена не будет.
    Unknown,
    /// С этого времени ждут ответа GitLab.
    Loading(Instant),
    Known(RequestInfo),
    Refused(InfoRefusal),
}

/// Запрос по набранной ссылке.
struct Download {
    link: String,
    number: u64,
    title: RequestTitle,
    /// Git скачивает его прямо сейчас.
    is_running: bool,
    /// Уже скачан.
    request: Option<PreparedRequest>,
    /// Нажали Enter: откроется, как только скачается.
    is_wanted: bool,
}

impl Download {
    fn new(link: String, number: u64) -> Self {
        Download {
            link,
            number,
            title: RequestTitle::Unknown,
            is_running: false,
            request: None,
            is_wanted: false,
        }
    }

    /// Строка запроса, в которой `number` - его номер; `now` нужно кадру кольца.
    fn row<'a>(&'a self, number: &'a str, now: Option<Instant>) -> RequestRow<'a> {
        let title = match (&self.request, &self.title) {
            (_, RequestTitle::Known(info)) => &*info.title,
            (Some(request), _) => &*request.info.title,
            _ => "",
        };
        let aside = match &self.title {
            RequestTitle::Unknown | RequestTitle::Known(_) => RequestAside::Nothing,
            RequestTitle::Loading(since) => {
                RequestAside::Loading(now.map_or(0, |now| spinner_frame(*since, now)))
            }
            RequestTitle::Refused(refusal) => {
                let (icon, text) = match refusal {
                    InfoRefusal::NoAccess => (Icon::Lock, UiText::RequestNoAccess),
                    InfoRefusal::NoConnection => (Icon::CloudOff, UiText::NetworkUnavailable),
                    InfoRefusal::Other(_) => (Icon::Error, UiText::RequestTitleUnknown),
                };

                RequestAside::Refusal(icon, t(text))
            }
        };

        RequestRow {
            number,
            matched_length: 0,
            title,
            link: &self.link,
            is_new: true,
            aside,
        }
    }
}

pub(super) struct Requests {
    /// Номер окошка: по нему прочитанное из буфера обмена попадает в то окошко, что его просило.
    number: u64,
    field: Field,
    list: List,
    download: Option<Download>,
    /// Подходящие недавние.
    recent: Vec<PreparedRequest>,
    recent_count: usize,
    /// Недавние прочитаны. До этого неизвестно, есть ли запрос в кэше, и он не скачивается: кэш
    /// помнит голову, которую показывали.
    has_read_recent: bool,
    refusal: Option<Refusal>,
}

/// Набранный номер запроса.
fn typed_number(text: &str) -> Option<&str> {
    let number = text.strip_prefix('!').unwrap_or(text);
    let is_number = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());

    is_number.then_some(number)
}

impl Requests {
    /// Вызывает `callback` с тем, что показывает окошко. Места от времени `now`
    /// не зависят: оно нужно только рисованию.
    fn with_view<R>(&self, now: Option<Instant>, callback: impl FnOnce(&RequestsView) -> R) -> R {
        let typed_text = self.field.text().trim();
        let matched_length = typed_number(typed_text).map_or(0, str::len);
        let numbers: Vec<String> = (self.recent.iter().map(|it| it.number.to_string())).collect();
        let title = |request: &'_ PreparedRequest| match &*request.info.title {
            "" => format!("!{}", request.number),
            title => title.to_owned(),
        };
        let titles: Vec<String> = self.recent.iter().map(title).collect();
        // Вставлена ссылка на скачанный раньше: он открывается из кэша.
        let is_cached = self.download.is_none() && parse_merge_request(typed_text).is_some();
        let recent_rows =
            (self.recent.iter().zip(&numbers).zip(&titles)).map(|((request, number), title)| {
                RequestRow {
                    number,
                    matched_length,
                    title,
                    link: &request.link,
                    is_new: false,
                    aside: match is_cached {
                        true => RequestAside::Cached,
                        false => RequestAside::Nothing,
                    },
                }
            });
        let new_number = (self.download.as_ref()).map(|it| it.number.to_string());
        let new_row =
            (self.download.iter().zip(&new_number)).map(|(it, number)| it.row(number, now));
        let rows: Vec<RequestRow> = new_row.chain(recent_rows).collect();
        let count = match self.recent.len() == self.recent_count {
            true => self.recent_count.to_string(),
            false => Phrase::ShownBranches {
                shown_count: self.recent.len(),
                total: self.recent_count,
            }
            .to_string(),
        };
        let has_group = !self.recent.is_empty() && !is_cached;
        let refusal = self.refusal.as_ref().map(Refusal::view);

        callback(&RequestsView {
            input: self.field.input(),
            rows: &rows,
            selected: self.list.selected(),
            group: match has_group {
                true => (t(UiText::RecentRequests), &count),
                false => ("", ""),
            },
            error: refusal.as_ref().map(|(icon, text)| (*icon, &**text)),
            has_connections: self.refusal == Some(Refusal::NoAccess),
        })
    }

    fn layout(&self, painter: &Painter, anchor: TitleAnchor) -> RequestsLayout {
        self.with_view(None, |view| {
            RequestsLayout::new(painter, anchor.area, anchor.left, view)
        })
    }

    /// Верх и низ каждой строки списка от его начала.
    fn edges(&self, painter: &Painter) -> Vec<(f64, f64)> {
        self.with_view(None, |view| request_row_edges(painter, view))
    }
}

/// Место под кнопкой "Открыть MR", а при открытом запросе - под его плашкой.
fn anchor(views: &ViewReader) -> Option<TitleAnchor> {
    let is_open = views.read::<super::view::OpenedRequest>(&()).is_some();

    title_anchor(views, if is_open { 1 } else { 2 })
}

impl ComputeView<Area> for Requests {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Prompt,
                accepts_text: true,
                sees_unhandled: false,
            }),
            takes_focus: true,
            actions: ACTIONS,
            ..AreaView::without_keys(AreaKind::InputLine {
                closes_on_outside_click: true,
                above_backdrop: true,
            })
        }
    }
}

impl ComputeView<Place> for Requests {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        views.place(&WINDOW_BACKGROUND);
        views.read::<super::view::BranchLabel>(&());
        views.read::<super::view::OpenedRequest>(&());
        let style = views.style();
        let Some(anchor) = anchor(&views.views()) else {
            return PlaceView::default();
        };
        let rect = with_measuring_pen(style, views.fonts(), |painter| {
            self.layout(painter, anchor).rect
        });

        Rect::new(
            f64::from(rect.left),
            f64::from(rect.top) + anchor.top as f64,
            f64::from(rect.width),
            rect.height as f64,
        )
        .into()
    }
}

impl Vcs {
    /// Открывает окошко, а открытое закрывает. Репозиторий проекту не нужен: запрос скачивается в
    /// кэш. Без проекта и пока переключается ветка, ничего не делает.
    pub(super) fn toggle_requests(&mut self, cx: &mut Cx<Self>) {
        if self.close_requests(cx) || !self.has_project() || self.branch_switch.is_some() {
            return;
        }
        self.opened_count += 1;
        let popup = Requests {
            number: self.opened_count,
            field: Field::new(""),
            list: List::new(0),
            download: None,
            recent: Vec::new(),
            recent_count: 0,
            has_read_recent: false,
            refusal: None,
        };
        self.requests.insert((), popup, cx);
        cx.focus(REQUESTS_AREA);
        self.update_requests(cx);
        self.ask_recent_requests(cx);
    }

    pub(super) fn recent_requests_received(
        &mut self,
        answer: Answer<Vec<PreparedRequest>>,
        cx: &mut Cx<Self>,
    ) {
        if let Answer::Cached(recent) | Answer::Fresh(recent) = answer {
            self.recent_requests = recent;
        }
        let Some(popup) = self.requests.get_mut(&(), cx) else {
            return;
        };
        popup.has_read_recent = true;
        // Ссылка, вставленная раньше, ждала их: запрос из недавних откроется из кэша.
        let waiting_download = popup.download.take_if(|it| !it.is_running);
        self.update_requests(cx);
        if waiting_download.is_some_and(|it| it.is_wanted) {
            self.submit_request(cx);
        }
    }

    /// Составляет окошко по набранному: номер отбирает недавние, новая ссылка скачивается.
    fn update_requests(&mut self, cx: &mut Cx<Self>) {
        let known_requests = self.recent_requests.clone();
        let Some(popup) = self.requests.get_mut(&(), cx) else {
            return;
        };
        let typed_text = popup.field.text().trim().to_owned();
        let request = parse_merge_request(&typed_text);
        let link = request.as_ref().map(plain_link);
        popup.recent_count = known_requests.len();
        popup.refusal = None;
        popup.list = List::new(0);
        popup.download.take_if(|it| Some(&it.link) != link.as_ref());
        let is_known = known_requests
            .iter()
            .any(|it| Some(&it.link) == link.as_ref());
        let is_shown = |it: &PreparedRequest| match (&link, typed_number(&typed_text)) {
            (Some(link), _) if is_known => it.link == *link,
            (Some(_), _) => true,
            (None, Some(number)) => it.number.to_string().starts_with(number),
            (None, None) => it
                .info
                .title
                .to_lowercase()
                .contains(&typed_text.to_lowercase()),
        };
        popup.recent = known_requests.into_iter().filter(is_shown).collect();
        if let Some(request) = request {
            let is_new = !is_known && popup.download.is_none();
            if let Some(link) = link.filter(|_| is_new) {
                popup.download = Some(Download::new(link, request.number));
                if popup.has_read_recent {
                    self.download_request(request, cx);
                }
            }
        } else if popup.recent.is_empty() && !typed_text.is_empty() {
            popup.refusal = Some(match typed_number(&typed_text) {
                Some(number) => Refusal::UnknownNumber(number.to_owned()),
                None => Refusal::NotALink,
            });
        }
    }

    /// Ждут ли открыть запрос по ссылке `link`.
    pub(super) fn is_request_wanted(&self, link: &str) -> bool {
        let download = self.requests.get(&()).and_then(|it| it.download.as_ref());

        download.is_some_and(|it| it.link == link && it.is_wanted)
    }

    /// Запрос по ссылке `link` в открытом окошке.
    fn download(&mut self, link: &str, cx: &mut Cx<Self>) -> Option<&mut Download> {
        let popup = self.requests.get_mut(&(), cx)?;

        popup.download.as_mut().filter(|it| it.link == link)
    }

    /// GitLab спрошен о названии: в строке запроса видно, что оно загружается.
    pub(super) fn request_info_asked(&mut self, link: &str, cx: &mut Cx<Self>) {
        let now = cx.now;
        if let Some(download) = self.download(link, cx)
            && matches!(download.title, RequestTitle::Unknown)
        {
            download.title = RequestTitle::Loading(now);
        }
    }

    /// Строка запроса по ссылке `link` показывает его название или отказ GitLab.
    pub(super) fn show_request_title(
        &mut self,
        link: &str,
        info: &Result<Option<RequestInfo>, InfoRefusal>,
        cx: &mut Cx<Self>,
    ) {
        if let Some(download) = self.download(link, cx) {
            download.title = match info {
                Ok(Some(info)) => RequestTitle::Known(info.clone()),
                Ok(None) => RequestTitle::Unknown,
                Err(refusal) => RequestTitle::Refused(refusal.clone()),
            };
        }
    }

    /// Отмечает, что запрос по ссылке `link` скачивается; `false` - начинать нечего: он уже
    /// скачивается или скачан, или в окошке теперь другой. Если окошко закрыли, запрос скачивается
    /// в кэш.
    pub(super) fn start_download(&mut self, link: &str, cx: &mut Cx<Self>) -> bool {
        let popup = self.requests.get_mut(&(), cx);
        let Some(download) = popup.and_then(|popup| popup.download.as_mut()) else {
            return true;
        };
        if download.link != link {
            return false;
        }

        download.request.is_none() && !std::mem::replace(&mut download.is_running, true)
    }

    pub(super) fn request_prepared(
        &mut self,
        answer: Answer<Result<PreparedRequest, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let result = match answer {
            Answer::Cached(result) | Answer::Fresh(result) => result,
            Answer::Failed => Err(UiText::InternalError.into()),
        };
        let popup = self.requests.get_mut(&(), cx);
        let Some(download) = popup.and_then(|popup| popup.download.as_mut()) else {
            // Окошко закрыли: скачанное ждёт в кэше.
            return;
        };
        match result {
            Ok(request) if request.link != download.link => {}
            Ok(mut request) => {
                download.is_running = false;
                // Сведения GitLab пришли, когда запрос уже скачивался без них.
                if let RequestTitle::Known(info) = &download.title
                    && request.info != *info
                {
                    if request.info.target != info.target {
                        // Изменения посчитаны не от той ветки.
                        let info = info.clone();

                        return self.fetch_request(&request.link, Some(info), cx);
                    }
                    request.info = info.clone();
                }
                if !download.is_wanted {
                    download.request = Some(request);

                    return;
                }
                self.requests.remove(&(), cx);
                self.open_request(request, cx);
            }
            Err(error) => {
                download.is_running = false;
                let refusal = Refusal::of(&error.raw_text());
                let is_told = matches!(download.title, RequestTitle::Refused(_))
                    && matches!(refusal, Refusal::NoAccess | Refusal::NoConnection);
                // О той же беде уже сказано в строке; Enter скачивает снова.
                if is_told && !download.is_wanted {
                    return;
                }
                cx.cancel(REQUEST_INFO);
                if let Some(popup) = self.requests.get_mut(&(), cx) {
                    popup.refusal = Some(refusal);
                    // Набрана ссылка: недавние к ней не относятся, и Enter их не открывает.
                    popup.download = None;
                    popup.recent.clear();
                }
            }
        }
    }

    /// Enter и щелчок: открывает выбранный запрос. Недавний, которого в кэше уже нет,
    /// скачивается снова.
    fn submit_request(&mut self, cx: &mut Cx<Self>) {
        // Открывается выбранное последним, что бы ни выбрали раньше.
        cx.cancel(CACHED);
        let Some(popup) = self.requests.get_mut(&(), cx) else {
            return;
        };
        let mut row = popup.list.selected();
        if let Some(download) = &mut popup.download {
            if row == 0 {
                match download.request.take() {
                    Some(request) => {
                        self.close_requests(cx);
                        self.open_request(request, cx);
                    }
                    None => {
                        download.is_wanted = true;
                        if !popup.has_read_recent {
                            return;
                        }
                        let (link, is_running) = (download.link.clone(), download.is_running);
                        match is_running {
                            true => {
                                cx.show_query(PREPARED, UiText::WorkViewing, WorkRank::Requested)
                            }
                            // Названия не ждут: открытый запрос узнает его сам.
                            false => self.fetch_request(&link, None, cx),
                        }
                    }
                }
                return;
            }
            download.is_wanted = false;
            row -= 1;
        }
        let Some(request) = popup.recent.get(row).cloned() else {
            // После отказа Enter спрашивает сервер снова.
            return self.update_requests(cx);
        };
        let checked_request = request.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            is_cached(system, &checked_request)
        });
        cx.query(query.in_slot(CACHED), move |answer| {
            VcsMsg::RequestChecked(request.clone(), answer)
        });
    }

    pub(super) fn request_checked(
        &mut self,
        request: PreparedRequest,
        answer: Answer<bool>,
        cx: &mut Cx<Self>,
    ) {
        if matches!(answer, Answer::Cached(true) | Answer::Fresh(true)) {
            self.requests.remove(&(), cx);

            return self.open_request(request, cx);
        }
        // Ответ о запросе по прежней ссылке начал бы его скачивание вместо этого.
        cx.cancel(REQUEST_INFO);
        if let Some(popup) = self.requests.get_mut(&(), cx) {
            // Название помнится с прошлого раза, а свежее узнает открытый запрос.
            popup.download = Some(Download {
                title: RequestTitle::Known(request.info.clone()),
                is_wanted: true,
                ..Download::new(request.link.clone(), request.number)
            });
            popup.recent.retain(|it| it.link != request.link);
            popup.list = List::new(0);
            self.fetch_request(&request.link, Some(request.info), cx);
        }
    }

    /// Закрывает окошко; `false` - оно и не было открыто. Выбранный в нём запрос, который ещё ищется в
    /// кэше, уже не открывается.
    pub(super) fn close_requests(&mut self, cx: &mut Cx<Self>) -> bool {
        cx.cancel(CACHED);

        self.requests.remove(&(), cx).is_some()
    }

    fn edit_request_list(
        &mut self,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut List, Rows, Instant),
    ) {
        let (style, now) = (cx.style(), cx.now);
        let Some((anchor, popup)) = anchor(&cx.views()).zip(self.requests.get(&())) else {
            return;
        };
        let (edges, view, row_height) = with_measuring_pen(style, cx.fonts(), |painter| {
            let height = popup.layout(painter, anchor).list.height as f64;

            (popup.edges(painter), height, request_row_height(painter))
        });
        let bottom = edges.last().map_or(0.0, |edges| edges.1);
        let rows = Rows::Uneven {
            edges: &edges,
            page: (view / row_height as f64).floor().max(1.0) as usize,
            view,
            max_top: (bottom - view).max(0.0),
        };
        if let Some(popup) = self.requests.get_mut(&(), cx) {
            edit(&mut popup.list, rows, now);
        }
    }

    /// Правит поле; если набранное изменилось, окошко составляется заново.
    fn edit_request_field(
        &mut self,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut Field, &mut Cx<Self>) -> FieldOutcome,
    ) {
        let Some(popup) = self.requests.get_mut(&(), cx) else {
            return;
        };
        let old_text = popup.field.text().to_owned();
        edit(&mut popup.field, cx);
        if popup.field.text() != old_text {
            // Выбрать успели из прежнего списка.
            cx.cancel(CACHED);
            self.update_requests(cx);
        }
    }

    pub(super) fn request_pasted(
        &mut self,
        number: u64,
        clipboard: ClipboardRead,
        cx: &mut Cx<Self>,
    ) {
        match clipboard {
            Ok(Some(clip)) if self.requests.get(&()).is_some_and(|it| it.number == number) => {
                self.edit_request_field(cx, |field, _| {
                    field.paste(&clip.text);

                    FieldOutcome::Edited
                });
            }
            Ok(_) => {}
            Err(error) => cx.tell_failure(UiText::Paste, error.of(UiText::Clipboard)),
        }
    }

    fn request_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let Some(number) = self.requests.get(&()).map(|it| it.number) else {
            return;
        };
        match action {
            KeyAction::CommonCancel | KeyAction::GitReview => {
                _ = self.close_requests(cx);
            }
            KeyAction::ListAccept => self.submit_request(cx),
            _ => {
                let mut is_taken = false;
                self.edit_request_list(cx, |list, rows, now| {
                    if let Some(row) = list.step(action, rows, false, |_| false) {
                        is_taken = true;
                        list.select(row, rows, now);
                    }
                });
                if !is_taken {
                    self.edit_request_field(cx, |field, cx| {
                        let paste = move |clipboard| VcsMsg::RequestPasted(number, clipboard);

                        field.act_with_clipboard(action, paste, cx)
                    });
                }
            }
        }
    }

    fn with_request_field(
        &mut self,
        at: Point,
        cx: &mut Cx<Self>,
        apply: impl FnOnce(&mut Field, (f64, FieldLayout), (&Fonts, Scale)),
    ) {
        let Some((anchor, popup)) = anchor(&cx.views()).zip(self.requests.get(&())) else {
            return;
        };
        let layout = with_measuring_pen(cx.style(), cx.fonts(), |painter| {
            popup.layout(painter, anchor).field(painter)
        });
        let (fonts, scale) = (cx.fonts(), cx.style().scale);
        if let Some(popup) = self.requests.get_mut(&(), cx) {
            apply(&mut popup.field, (at.x, layout), (fonts, scale));
        }
    }

    pub(super) fn requests_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(action, _) => self.request_action(action, cx),
            Input::Text(text) => self.edit_request_field(cx, |field, _| field.insert_typed(&text)),
            Input::Close => _ = self.close_requests(cx),
            Input::Pointer {
                at,
                button: Button::Left,
                spot: HitSpot::Requests(spot),
                clicks,
            } => match spot {
                RequestsSpot::Row(row) => {
                    if let Some(popup) = self.requests.get_mut(&(), cx) {
                        popup.list.select_without_scroll(row);
                    }
                    self.submit_request(cx);
                }
                RequestsSpot::Connections => {
                    self.close_requests(cx);
                    cx.send(SettingsScreenMsg::Toggle { connections: true });
                }
                RequestsSpot::Field => {
                    let modifiers = cx.read::<HeldModifiers>(&());
                    let is_shift_held = modifiers.is_some_and(|it| it.has(Mods::SHIFT));
                    self.with_request_field(at, cx, |field, pointer, fonts| {
                        field.press(pointer, (clicks, is_shift_held), fonts);
                    });
                    cx.capture_pointer(PointerCapture::FieldSelection);
                }
                RequestsSpot::Outside | RequestsSpot::Background => {}
            },
            Input::Drag {
                at,
                spot: HitSpot::Requests(RequestsSpot::Field),
                ..
            } => self.with_request_field(at, cx, Field::drag_selection),
            Input::Wheel { delta, phase, .. } => self.requests_wheel((delta, phase), cx),
            _ => {}
        }
    }

    fn requests_wheel(&mut self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        let row = with_measuring_pen(cx.style(), cx.fonts(), request_row_height);
        self.edit_request_list(cx, |list, rows, now| {
            list.wheel(wheel, row as f64, rows, now)
        });
    }

    pub(super) fn requests_hit_test(
        &self,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let (popup, anchor) = self.requests.get(&()).zip(anchor(views))?;
        let point = (at.x, at.y - anchor.top as f64);
        let spot = with_measuring_pen(views.style(), views.fonts(), |painter| {
            let layout = popup.layout(painter, anchor);
            let y = point.1 - layout.list.top as f64 + popup.list.drawn_top(now);
            let edges = popup.edges(painter);
            let row = (edges.iter()).position(|(top, bottom)| (*top..*bottom).contains(&y));

            layout.under(painter, point, row)
        });
        let on_spot = HitInfo {
            spot: HitSpot::Requests(spot),
            cursor_icon: CursorIcon::Pointer,
            ..HitInfo::default()
        };

        Some(match spot {
            RequestsSpot::Row(row) => HitInfo {
                click_group: (1, row),
                ..on_spot
            },
            RequestsSpot::Connections => on_spot,
            RequestsSpot::Field => HitInfo {
                cursor_icon: CursorIcon::Text,
                ..on_spot
            },
            RequestsSpot::Background | RequestsSpot::Outside => HitInfo::default(),
        })
    }

    pub(super) fn requests_paint(
        &self,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let Some((popup, anchor)) = self.requests.get(&()).zip(anchor(views)) else {
            return;
        };
        let hovered = match views.hovered_spot(&REQUESTS_AREA) {
            Some(HitSpot::Requests(spot)) => Some(spot),
            _ => None,
        };
        let fonts = views.fonts();
        let mut painter = Painter { out, style, fonts };
        let area = pepe_ui::draw::PixelRect {
            top: anchor.top,
            ..anchor.area
        };
        painter.part(area, |painter| {
            popup.with_view(Some(now), |view| {
                let layout = RequestsLayout::new(painter, anchor.area, anchor.left, view);
                layout.paint(painter, view, popup.list.drawn_top(now), hovered);
            });
        });
    }

    /// Когда показать следующий кадр кольца у загружаемого названия.
    pub(super) fn request_title_deadline(&self, now: Instant) -> Option<Instant> {
        match self.requests.get(&())?.download.as_ref()?.title {
            RequestTitle::Loading(since) => Some(next_spinner_frame(since, now)),
            _ => None,
        }
    }

    pub(super) fn requests_deadline(&self, now: Instant) -> Option<Instant> {
        self.requests.get(&())?.list.animation_end(now)
    }
}
