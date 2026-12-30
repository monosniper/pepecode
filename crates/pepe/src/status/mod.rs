//! Строка статуса: сообщение, значок идущей работы и сведения, которые публикуют другие компоненты, а
//! ещё уведомление о правиле языка. Раскладывает и рисует строку `StatusBarLayout`.

pub mod msg;
mod rule_toast;
pub mod view;
mod work_log;

use std::{path::PathBuf, time::Instant};

use msg::{StatusEvent, StatusMsg};
use pepe_lib::infra::{log, panics::internal_error};
use pepe_ui::{
    draw::{
        self, DrawList, UiStyle,
        parts::{
            Painter, StatusBarLayout, StatusBarView, StatusNotice, StatusPart, StatusSpot,
            StatusWork, Tone,
        },
    },
    text::{UiText, t},
};
use rule_toast::{RULE_TOAST, RuleToast};
use view::{
    NOTICE_LIFETIME, Notice, NoticeView, RULE_TOAST_TIME, STATUS_AREA, StandingNotice,
    StandingNoticeView, StandingRank, next_spinner_frame, shown_parts, shown_work, spinner_frame,
    standing_notice, works,
};
use work_log::LoggedWork;

use crate::{
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, ExecEvent, RedrawNeed,
        TrackedMap, TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{Action, Button, CursorIcon, HitInfo, HitSpot, Input, TooltipContent, TooltipText},
        view::{Area, AreaId, AreaKind, AreaView, Place, PlaceId, Point, Rect, WorkId},
        views_from_state,
    },
    highlighting::msg::HighlightingEvent,
    texts::msg::{OpenParams, TextsEvent, TextsMsg},
    widget::with_measuring_pen,
};

const SPINNER_DEADLINE: &str = "кадр знака работы";
const NOTICE_DEADLINE: &str = "конец сообщения";
const TOAST_DEADLINE: &str = "конец уведомления о правиле";

/// Сообщение, которое показывает строка.
#[derive(Default)]
struct StatusMessages {
    notice: Option<NoticeView>,
}

struct StatusArea;

pub struct Status {
    messages: TrackedMap<StatusMessages>,
    area: TrackedMap<StatusArea>,
    /// Уведомление о добавленном правиле языка.
    rule_toast: TrackedMap<RuleToast>,
    /// С какого времени без перерыва показан значок работы: от него считаются кадры вращения.
    indicator_since: Option<Instant>,
    journal: Option<PathBuf>,
    /// Показанная работа, о которой сказано в журнале; только в режиме отладки.
    logged_work: Option<LoggedWork>,
    /// Показано сообщение о внутренней ошибке: команда из того же действия, что её вызвало,
    /// сообщения не убирает.
    shows_internal_error: bool,
    /// Когда сообщение погаснет само; ошибка ждёт действия пользователя.
    notice_ends_at: Option<Instant>,
    /// Пользователь что-то сделал после того, как появилось сообщение: начавшаяся теперь работа -
    /// уже о другом.
    is_notice_past: bool,
    /// Идущие работы: по ним узнаётся новая.
    works: Vec<WorkId>,
}

views_from_state! { Status {
    messages: StatusMessages[id: ()] => { Notice(id) }
    area: StatusArea[id: ()] => { Area(STATUS_AREA) }
    rule_toast: RuleToast[id: ()] => {
        Area(RULE_TOAST),
        Place(PlaceId { area: RULE_TOAST, .. }) = PlaceId::self_placed(RULE_TOAST),
    }
} }

impl ComputeView<Notice> for StatusMessages {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Option<NoticeView> {
        let standing = {
            let ids: Vec<_> = views.ids::<StandingNotice>().collect();
            for id in ids {
                views.read::<StandingNotice>(id);
            }

            standing_notice(&views.views())
        };
        let shown = |notice: &StandingNoticeView| NoticeView {
            text: notice.text.to_string(),
            tone: notice.tone,
        };
        let is_above = |notice: &&StandingNoticeView| notice.rank == StandingRank::AboveNotices;
        let above = standing.as_ref().filter(is_above);

        (above.map(shown))
            .or_else(|| self.notice.clone())
            .or_else(|| standing.as_ref().map(shown))
    }
}

impl ComputeView<Area> for StatusArea {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Pane)
    }
}

impl Default for Status {
    fn default() -> Self {
        Status {
            messages: TrackedMap::with_initial([((), StatusMessages::default())]),
            area: TrackedMap::with_initial([((), StatusArea)]),
            rule_toast: TrackedMap::default(),
            indicator_since: None,
            journal: None,
            logged_work: None,
            shows_internal_error: false,
            notice_ends_at: None,
            is_notice_past: false,
            works: Vec::new(),
        }
    }
}

impl Status {
    fn show_notice(&mut self, text: String, tone: Tone, cx: &mut Cx<Self>) {
        log!("сообщение: {text}");
        self.shows_internal_error = false;
        self.is_notice_past = false;
        self.notice_ends_at = match tone {
            Tone::Plain | Tone::Done => Some(cx.now + NOTICE_LIFETIME),
            Tone::Error => None,
        };
        if let Some(messages) = self.messages.get_mut(&(), cx) {
            messages.notice = Some(NoticeView { text, tone });
        }
    }

    fn clear_notice(&mut self, cx: &mut Cx<Self>) {
        self.notice_ends_at = None;
        let has_notice = self
            .messages
            .get(&())
            .is_some_and(|messages| messages.notice.is_some());
        if has_notice && let Some(messages) = self.messages.get_mut(&(), cx) {
            messages.notice = None;
        }
    }

    /// Сменились идущие работы. Новая убирает сообщение о прошлой, если начата действием
    /// пользователя: о только что сделанном оно видно и рядом с работой, которую сделанное вызвало.
    fn works_changed(&mut self, cx: &mut Cx<Self>) {
        let views = cx.views();
        let works: Vec<_> = works(&views).map(|work| work.id).collect();
        let has_started = works.iter().any(|work| !self.works.contains(work));
        self.works = works;
        if has_started && self.is_notice_past {
            self.clear_notice(cx);
        }
    }

    /// Собирает то, что показывает строка на месте `rect`, раскладывает и передаёт в `callback`.
    fn with_bar<R>(
        &self,
        rect: Rect,
        now: Instant,
        views: &ViewReader,
        callback: impl FnOnce(&StatusBarView, &StatusBarLayout) -> R,
    ) -> R {
        let spinner_frame = spinner_frame(self.indicator_since.unwrap_or(now), now) as usize;
        let notice = views.read::<Notice>(&()).and_then(Option::as_ref);
        let view = StatusBarView {
            parts: shown_parts(views).map(|(_, part)| part).collect(),
            notice: notice.map(|notice| StatusNotice {
                text: &notice.text,
                tone: notice.tone,
                is_clickable: notice.text == internal_error(),
            }),
            work: shown_work(views).map(|work| StatusWork {
                label: t(work.label),
                look: work.look,
                percent: work.percent,
                spinner_frame,
                can_stop: work.can_stop,
            }),
        };
        let area = rect.area();
        let layout = with_measuring_pen(views.style(), views.fonts(), |painter| {
            StatusBarLayout::new(painter, &view, (area.width, area.height))
        });

        callback(&view, &layout)
    }

    /// Нажимаемая часть строки под точкой окна `at` и её место в окне.
    fn spot_at(&self, at: Point, now: Instant, views: &ViewReader) -> Option<(StatusSpot, Rect)> {
        let bar = views.place(&STATUS_AREA)?.1.rect;

        self.with_bar(bar, now, views, |_, layout| {
            let spot = layout.under((at.x - bar.x, at.y - bar.y))?;

            Some((spot, window_rect(layout.rect(spot)?, bar)))
        })
    }

    /// Нажата часть `spot`; сведения разбирает тот, кто их публикует.
    fn press(&mut self, spot: HitSpot, cx: &mut Cx<Self>) {
        let views = cx.views();
        match spot {
            HitSpot::StatusPart(slot) => {
                let mut parts = shown_parts(&views);
                let component = parts.find_map(|(component, part)| {
                    let StatusPart { slot: it, .. } = part;

                    (*it == slot).then_some(component)
                });
                let place = views.place(&STATUS_AREA).and_then(|(_, bar)| {
                    self.with_bar(bar.rect, cx.now, &views, |_, layout| {
                        Some(window_rect(layout.rect(StatusSpot::Part(slot))?, bar.rect))
                    })
                });
                if let Some((component, place)) = component.zip(place) {
                    cx.emit(StatusEvent::PartChosen {
                        component,
                        slot,
                        place,
                    });
                }
            }
            HitSpot::StopWork => {
                if let Some(work) = shown_work(&views).filter(|work| work.can_stop) {
                    cx.emit(StatusEvent::StopChosen(work.id));
                }
            }
            HitSpot::Notice => {
                if let Some(path) = self.journal.clone() {
                    let params = OpenParams {
                        show: true,
                        ..OpenParams::default()
                    };
                    cx.send(TextsMsg::Open {
                        path,
                        at: None,
                        params,
                    });
                }
            }
            _ => {}
        }
    }
}

/// Место `rect`, отсчитанное от угла строки `bar`, в окне.
fn window_rect(rect: draw::Rect, bar: Rect) -> Rect {
    Rect::new(
        bar.x + f64::from(rect.left),
        bar.y + f64::from(rect.top),
        f64::from(rect.width),
        rect.height as f64,
    )
}

fn spot_of(hit: HitSpot) -> Option<StatusSpot> {
    Some(match hit {
        HitSpot::Notice => StatusSpot::Notice,
        HitSpot::WorkIndicator => StatusSpot::Work,
        HitSpot::StopWork => StatusSpot::StopWork,
        HitSpot::StatusPart(slot) => StatusSpot::Part(slot),
        _ => return None,
    })
}

impl Component for Status {
    const ID: ComponentId = ComponentId::Status;
    const WATCHES: &'static [ViewTypeId] = &[ViewTypeId::QueryWorks, ViewTypeId::Works];
    type Msg = StatusMsg;
    type Event = StatusEvent;

    fn handle(&mut self, msg: StatusMsg, cx: &mut Cx<Self>) {
        match msg {
            StatusMsg::Clear => self.clear_notice(cx),
            StatusMsg::RuleAdded(added_rule) => self.show_added_rule(added_rule, cx),
            StatusMsg::Show(text) => self.show_notice(text, Tone::Plain, cx),
            StatusMsg::Fail(text) => self.show_notice(text, Tone::Error, cx),
            StatusMsg::Done(text) => self.show_notice(text, Tone::Done, cx),
            StatusMsg::Journal(path) => self.journal = Some(path),
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::UserInput(_)) => {
                self.shows_internal_error = false;
                self.is_notice_past = true;
            }
            Event::Texts(TextsEvent::CommandDone { is_jump: false, .. } | TextsEvent::Saving)
                if !self.shows_internal_error =>
            {
                self.clear_notice(cx);
            }
            Event::Exec(ExecEvent::ComponentPanicked(_) | ExecEvent::InternalError) => {
                self.show_notice(internal_error().into(), Tone::Error, cx);
                self.shows_internal_error = true;
            }
            Event::Exec(ExecEvent::RescueFailed) => {
                self.show_notice(t(UiText::CopyNotWritten).into(), Tone::Error, cx);
                self.shows_internal_error = true;
            }
            Event::Exec(ExecEvent::ActionRefused(reason)) => {
                self.show_notice(t(*reason).into(), Tone::Plain, cx)
            }
            Event::Exec(ExecEvent::LanguageChanged) => self.clear_notice(cx),
            Event::Highlighting(HighlightingEvent::Failed(text)) => {
                self.show_notice(text.clone(), Tone::Error, cx)
            }
            _ => {}
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::QueryWorks(()) | ViewId::Works(_) => {
                self.works_changed(cx);
                let shown_at = shown_work(&cx.views()).map(|_| cx.now);
                self.indicator_since =
                    shown_at.map(|shown_at| self.indicator_since.unwrap_or(shown_at));
                if log::is_debug() {
                    self.log_work(cx.now, &cx.views());
                }
            }
            _ => {}
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match input {
            _ if *area == AreaId::Toasts => self.rule_toast_input(input, cx),
            Input::Pointer {
                button: Button::Left,
                spot,
                ..
            } => self.press(spot, cx),
            _ => {}
        }
    }

    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        if *area == AreaId::Toasts {
            return self.rule_toast_hit_test(at, views);
        }
        let hit_info = match self.spot_at(at, now, views) {
            // Ход работы только показывает: останавливает её крестик.
            Some((StatusSpot::Work, _)) => HitInfo {
                spot: HitSpot::WorkIndicator,
                ..HitInfo::default()
            },
            Some((StatusSpot::StopWork, anchor)) => HitInfo {
                spot: HitSpot::StopWork,
                cursor_icon: CursorIcon::Pointer,
                keeps_focus: true,
                tooltip: Some(TooltipContent {
                    text: TooltipText::Text(t(UiText::StopWork).into()),
                    anchor,
                }),
                ..HitInfo::default()
            },
            Some((StatusSpot::Notice, _)) => HitInfo {
                spot: HitSpot::Notice,
                cursor_icon: CursorIcon::Pointer,
                ..HitInfo::default()
            },
            // Если список или меню, которое часть открывает, уже раскрыто, нажатие туда же
            // закрывает его.
            Some((StatusSpot::Part(slot), _)) => HitInfo {
                action: Some(Action::Menu),
                cursor_icon: CursorIcon::Pointer,
                spot: HitSpot::StatusPart(slot),
                ..HitInfo::default()
            },
            None => HitInfo::default(),
        };

        Some(hit_info.with_wheel_to_text())
    }

    fn paint(
        &self,
        area: &AreaId,
        rect: Rect,
        now: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        match area {
            AreaId::Toasts => self.rule_toast_paint(rect, (style, views), out),
            _ => {
                let hovered = views.hovered_spot(&STATUS_AREA).and_then(spot_of);
                let fonts = views.fonts();
                self.with_bar(rect, now, views, |view, layout| {
                    Painter { out, style, fonts }.part(rect.area(), |painter| {
                        layout.paint(painter, view, hovered);
                    });
                });
            }
        }
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self.notice_ends_at.is_some_and(|at| at <= cx.now) {
            self.clear_notice(cx);
        }
        let is_over = |toast: &RuleToast| toast.closes_at <= cx.now;
        if self.rule_toast.get(&()).is_some_and(is_over) {
            self.rule_toast.remove(&(), cx);
        }
    }

    /// Когда показать следующий кадр значка или убрать сообщение; значок с процентами не вращается.
    fn next_deadline(&self, now: Instant, views: &ViewReader) -> Option<Deadline> {
        let spins = shown_work(views).is_some_and(|work| work.percent.is_none());
        let spinner = (self.indicator_since.filter(|_| spins)).map(|since| Deadline {
            at: next_spinner_frame(since, now),
            redraw: RedrawNeed::AtDeadline,
            name: SPINNER_DEADLINE,
        });
        let notice = self.notice_ends_at.map(|at| Deadline {
            at,
            redraw: RedrawNeed::Nothing,
            name: NOTICE_DEADLINE,
        });

        let toast = self.rule_toast.get(&()).map(|toast| Deadline {
            at: toast.closes_at,
            redraw: RedrawNeed::Nothing,
            name: TOAST_DEADLINE,
        });

        Deadline::nearest([spinner, notice, toast])
    }

    /// Убирает сообщение.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Status {
            messages: std::mem::take(&mut self.messages),
            journal: self.journal.take(),
            works: std::mem::take(&mut self.works),
            ..Status::default()
        };
        self.clear_notice(cx);
    }
}
