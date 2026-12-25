//! Окошко "Открыть MR": ссылка на любой запрос или номер из недавних. Новая ссылка скачивается
//! сразу, скачанный раньше запрос открывается из кэша.

use std::time::Instant;

use pepe_lib::vcs::{
    git::parse_merge_request,
    merge_requests::{PreparedRequest, plain_link},
    remote::{RemoteRefusal, refusal},
};
use pepe_ui::{
    draw::{
        DrawList, FieldLayout, Fonts, Icon, Scale, UiStyle,
        parts::{
            Painter, RequestRow, RequestsLayout, RequestsSpot, RequestsView, request_row_height,
        },
    },
    keys::Mods,
    text::{Phrase, UiText, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Vcs,
    msg::VcsMsg,
    review::{PREPARED, is_cached},
    title_anchor::{TitleAnchor, title_anchor},
};
use crate::{
    exec::{
        ComponentId, ComputeView, Cx, TrackingReader, ViewReader,
        input::{Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction, PointerCapture},
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, HeldModifiers, KeyHandling, Place,
            PlaceView, Point, Rect, WorkIndicator,
        },
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    layout::view::WINDOW_BACKGROUND,
    settings_screen::msg::SettingsScreenMsg,
    status::msg::StatusMsg,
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
            Refusal::UnknownNumber(number) => {
                (Icon::Error, Phrase::NoRecentRequest(number).to_string())
            }
            Refusal::NotALink => (Icon::Error, t(UiText::PasteRequestLink).into()),
            Refusal::Other(error) => (Icon::Error, error.clone()),
        }
    }
}

/// Запрос по набранной ссылке.
struct Download {
    link: String,
    number: u64,
    /// Название от GitLab; пустое - его ещё нет или не будет.
    title: String,
    /// Уже скачан.
    request: Option<PreparedRequest>,
    /// Нажали Enter: откроется, как только скачается.
    is_wanted: bool,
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
    refusal: Option<Refusal>,
}

/// Набранный номер запроса.
fn typed_number(text: &str) -> Option<&str> {
    let number = text.strip_prefix('!').unwrap_or(text);
    let is_number = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());

    is_number.then_some(number)
}

impl Requests {
    fn row_count(&self) -> usize {
        self.recent.len() + usize::from(self.download.is_some())
    }

    /// Вызывает `callback` с тем, что показывает окошко.
    fn with_view<R>(&self, callback: impl FnOnce(&RequestsView) -> R) -> R {
        let typed_text = self.field.text().trim();
        let matched_length = typed_number(typed_text).map_or(0, str::len);
        let number = |number: u64| number.to_string();
        let numbers: Vec<String> = (self.download.iter().map(|it| number(it.number)))
            .chain(self.recent.iter().map(|it| number(it.number)))
            .collect();
        let title = |request: &'_ PreparedRequest| match &*request.info.title {
            "" => format!("!{}", request.number),
            title => title.to_owned(),
        };
        let download_title = |it: &Download| match (&it.request, &*it.title) {
            (Some(request), _) => title(request),
            (None, "") => format!("!{}", it.number),
            (None, title) => title.to_owned(),
        };
        let titles: Vec<String> = (self.download.iter().map(download_title))
            .chain(self.recent.iter().map(title))
            .collect();
        let downloads = self
            .download
            .iter()
            .map(|it| (&it.link, it.is_wanted, false));
        // Вставлена ссылка на скачанный раньше: он открывается из кэша.
        let is_cached = self.download.is_none() && parse_merge_request(typed_text).is_some();
        let links = downloads.chain(self.recent.iter().map(|it| (&it.link, false, is_cached)));
        let rows = numbers.iter().zip(&titles).zip(links);
        let rows: Vec<RequestRow> = rows
            .map(
                |((number, title), (link, is_loading, is_cached))| RequestRow {
                    number,
                    matched_length,
                    title,
                    link,
                    is_loading,
                    is_cached,
                },
            )
            .collect();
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
        self.with_view(|view| RequestsLayout::new(painter, anchor.area, anchor.left, view))
    }

    fn rows(&self, painter: &Painter, layout: &RequestsLayout) -> Rows<'static> {
        Rows::PartialLast {
            count: self.row_count(),
            page: layout.list.height as f64 / request_row_height(painter) as f64,
        }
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
                keeps_focus: false,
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
    /// кэш. Без проекта ничего не делает.
    pub(super) fn toggle_requests(&mut self, cx: &mut Cx<Self>) {
        if self.requests.remove(&(), cx).is_some() || !self.has_project() {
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
            self.update_requests(cx);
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
                popup.download = Some(Download {
                    link,
                    number: request.number,
                    title: String::new(),
                    request: None,
                    is_wanted: false,
                });
                self.download_request(request, cx);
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

    /// Строка скачиваемого запроса по ссылке `link` показывает его название.
    pub(super) fn show_request_title(&mut self, link: &str, title: &str, cx: &mut Cx<Self>) {
        let popup = self.requests.get_mut(&(), cx);
        if let Some(download) = popup.and_then(|it| it.download.as_mut())
            && download.link == link
        {
            download.title = title.to_owned();
        }
    }

    pub(super) fn request_prepared(
        &mut self,
        answer: Answer<Result<PreparedRequest, String>>,
        cx: &mut Cx<Self>,
    ) {
        let result = match answer {
            Answer::Cached(result) | Answer::Fresh(result) => result,
            Answer::Failed => Err(pepe_lib::infra::panics::internal_error().to_owned()),
        };
        let popup = self.requests.get_mut(&(), cx);
        let download = popup.and_then(|popup| Some((popup.download.as_mut()?, &mut popup.refusal)));
        let Some((download, refusal)) = download else {
            // Окошко закрыли: скачанное ждёт в кэше.
            return;
        };
        match result {
            Ok(request) if request.link != download.link => {}
            Ok(request) if download.is_wanted => {
                self.requests.remove(&(), cx);
                self.open_request(request, cx);
            }
            Ok(request) => download.request = Some(request),
            Err(error) => {
                *refusal = Some(Refusal::of(&error));
                if let Some(popup) = self.requests.get_mut(&(), cx) {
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
        let Some(popup) = self.requests.get_mut(&(), cx) else {
            return;
        };
        let mut row = popup.list.selected();
        if let Some(download) = &mut popup.download {
            if row == 0 {
                match download.request.take() {
                    Some(request) => {
                        self.requests.remove(&(), cx);
                        self.open_request(request, cx);
                    }
                    None => {
                        download.is_wanted = true;
                        cx.show_indicator(PREPARED, WorkIndicator::PreparingReview);
                    }
                }
                return;
            }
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
        let Some(target) = parse_merge_request(&request.link) else {
            return;
        };
        if let Some(popup) = self.requests.get_mut(&(), cx) {
            popup.download = Some(Download {
                link: request.link.clone(),
                number: request.number,
                title: String::new(),
                request: None,
                is_wanted: true,
            });
            popup.recent.retain(|it| it.link != request.link);
            popup.list = List::new(0);
            self.download_request(target, cx);
        }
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
        let rows = with_measuring_pen(style, cx.fonts(), |painter| {
            let layout = popup.layout(painter, anchor);

            popup.rows(painter, &layout)
        });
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
            Err(error) => cx.send(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }

    fn request_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let Some(number) = self.requests.get(&()).map(|it| it.number) else {
            return;
        };
        match action {
            KeyAction::CommonCancel | KeyAction::GitReview => {
                _ = self.requests.remove(&(), cx);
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
            Input::Close => _ = self.requests.remove(&(), cx),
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
                    self.requests.remove(&(), cx);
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
            let size = (request_row_height(painter), layout.list.height);
            let y = point.1 - layout.list.top as f64;
            let row = popup.list.row_at(y, size, popup.row_count(), now);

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
            popup.with_view(|view| {
                let layout = RequestsLayout::new(painter, anchor.area, anchor.left, view);
                let size = (request_row_height(painter), layout.list.height);
                let visible = popup.list.visible(size, popup.row_count(), now);
                layout.paint(painter, view, visible, hovered);
            });
        });
    }

    pub(super) fn requests_deadline(&self, now: Instant) -> Option<Instant> {
        self.requests.get(&())?.list.animation_end(now)
    }
}
