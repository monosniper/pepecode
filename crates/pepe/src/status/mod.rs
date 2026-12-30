//! Строка статуса: сообщение, значок идущей работы и сведения, которые публикуют другие компоненты.
//! Раскладывает и рисует её `StatusBarLayout`. Сообщения, с которыми можно что-то сделать, стоят
//! уведомлениями в углу окна, а подробности любого открывает окошко с выводом.

pub mod msg;
mod output;
mod toasts;
pub mod view;
mod work_log;

use std::{path::PathBuf, time::Instant};

use msg::{Detail, Notice, Origin, ShownOutput, StatusEvent, StatusMsg};
use output::{OUTPUT_AREA, Output};
use pepe_lib::infra::{log, secrets::without_secrets};
use pepe_ui::{
    draw::{
        self, DrawList, UiStyle,
        parts::{
            Painter, StatusBarLayout, StatusBarView, StatusNotice, StatusPart, StatusSpot,
            StatusWork, Tone,
        },
    },
    text::{UiText, Wording, t},
};
use toasts::Toasts;
use view::{
    BarNotice, NoticeView, Placement, STATUS_AREA, StandingNotice, StandingNoticeView,
    StandingRank, TOASTS_AREA, next_spinner_frame, placement, shown_parts, shown_work,
    spinner_frame, standing_notice, works,
};
use work_log::LoggedWork;

use crate::{
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, ExecEvent, RedrawNeed,
        TrackedMap, TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{Action, Button, CursorIcon, HitInfo, HitSpot, Input, TooltipContent, TooltipText},
        view::{Area, AreaId, AreaKind, AreaView, Place, PlaceId, Point, Project, Rect, WorkId},
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    texts::msg::{OpenParams, TextsMsg},
    widget::with_measuring_pen,
};

const JOURNAL: RequestSlot = RequestSlot::new("journal");

const SPINNER_DEADLINE: &str = "кадр знака работы";
const NOTICE_DEADLINE: &str = "конец сообщения";
const OUTPUT_DEADLINE: &str = "прокрутка окошка с выводом";

/// Сообщение, которое показывает строка.
#[derive(Default)]
struct StatusMessages {
    notice: Option<Notice>,
}

/// Подробности последнего сообщения, у которого они были: его самого уже может не быть.
struct LastDetail {
    title: Wording,
    detail: Detail,
}

struct StatusArea;

pub struct Status {
    messages: TrackedMap<StatusMessages>,
    area: TrackedMap<StatusArea>,
    toasts: TrackedMap<Toasts>,
    /// Открытое окошко с выводом.
    output: TrackedMap<Output>,
    last_detail: Option<LastDetail>,
    /// С какого времени без перерыва показан значок работы: от него считаются кадры вращения.
    indicator_since: Option<Instant>,
    /// Показанная работа, о которой сказано в журнале; только в режиме отладки.
    logged_work: Option<LoggedWork>,
    /// Корень открытого проекта: сообщения о делах прежнего здесь ни к чему.
    project: PathBuf,
    /// Когда сообщение погаснет само; ошибка ждёт действия пользователя.
    notice_ends_at: Option<Instant>,
    /// Пользователь что-то сделал после того, как появилось сообщение: начавшаяся теперь работа -
    /// уже о другом.
    is_notice_past: bool,
    /// Идущие работы: по ним узнаётся новая.
    works: Vec<WorkId>,
}

views_from_state! { Status {
    messages: StatusMessages[id: ()] => { BarNotice(id) }
    area: StatusArea[id: ()] => { Area(STATUS_AREA) }
    toasts: Toasts[id: ()] => {
        Area(TOASTS_AREA),
        Place(PlaceId { area: TOASTS_AREA, .. }) = PlaceId::self_placed(TOASTS_AREA),
    }
    output: Output[id: ()] => {
        Area(OUTPUT_AREA),
        Place(PlaceId { area: OUTPUT_AREA, .. }) = PlaceId::self_placed(OUTPUT_AREA),
    }
} }

impl ComputeView<BarNotice> for StatusMessages {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Option<NoticeView> {
        let standing = {
            let ids: Vec<_> = views.ids::<StandingNotice>().collect();
            for id in ids {
                views.read::<StandingNotice>(id);
            }

            standing_notice(&views.views())
        };
        let shown = |notice: &StandingNoticeView| NoticeView {
            text: notice.text.clone(),
            tone: notice.tone,
            detail: None,
        };
        let own = self.notice.as_ref().map(|notice| NoticeView {
            text: notice.text.clone(),
            tone: notice.tone,
            detail: notice.detail.as_ref().map(Detail::button),
        });
        let is_above = |notice: &&StandingNoticeView| notice.rank == StandingRank::AboveNotices;
        let above = standing.as_ref().filter(is_above);

        (above.map(shown))
            .or(own)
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
            toasts: TrackedMap::default(),
            output: TrackedMap::default(),
            last_detail: None,
            indicator_since: None,
            logged_work: None,
            project: PathBuf::new(),
            notice_ends_at: None,
            is_notice_past: false,
            works: Vec::new(),
        }
    }
}

impl Status {
    /// Показывает сообщение взамен прежнего о том же деле.
    fn notify(&mut self, notice: Notice, cx: &mut Cx<Self>) {
        log!("сообщение: {}", notice.text);
        self.withdraw(|origin| *origin == notice.origin, cx);
        if let Some(detail) = &notice.detail {
            if let Detail::Output { text, .. } = detail {
                log!("подробности: {}", without_secrets(text));
            }
            self.last_detail = Some(LastDetail {
                title: notice.text.clone(),
                detail: detail.clone(),
            });
        }
        self.notice_ends_at = match placement(&notice) {
            Placement::Toast => return self.add_toast(notice, cx),
            Placement::Bar(lifetime) => Some(cx.now + lifetime),
            Placement::BarUntilInput => None,
        };
        self.is_notice_past = false;
        if let Some(messages) = self.messages.get_mut(&(), cx) {
            messages.notice = Some(notice);
        }
    }

    /// Сообщение самой строки: о том, что случилось в редакторе, а не в деле компонента.
    fn notify_own(&mut self, tone: Tone, text: UiText, cx: &mut Cx<Self>) {
        self.notify(
            Notice::new(Origin::new(ComponentId::Status, text), tone, text),
            cx,
        );
    }

    /// Внутренняя ошибка; подробности её - журнал.
    fn notify_internal_error(&mut self, cx: &mut Cx<Self>) {
        let text = UiText::InternalError;
        let origin = Origin::new(ComponentId::Status, text);
        let notice = Notice {
            detail: Some(Detail::Journal),
            ..Notice::new(origin, Tone::Error, text)
        };
        self.notify(notice, cx);
    }

    /// Убирает сообщения о делах, которые подходят под `is_dropped`.
    fn withdraw(&mut self, is_dropped: impl Fn(&Origin) -> bool, cx: &mut Cx<Self>) {
        let messages = self.messages.get(&());
        let shown = messages.and_then(|messages| messages.notice.as_ref());
        if shown.is_some_and(|notice| is_dropped(&notice.origin)) {
            self.clear_notice(cx);
        }
        self.drop_toasts(is_dropped, cx);
    }

    fn clear_notice(&mut self, cx: &mut Cx<Self>) {
        self.notice_ends_at = None;
        let messages = self.messages.get(&());
        if messages.is_some_and(|messages| messages.notice.is_some())
            && let Some(messages) = self.messages.get_mut(&(), cx)
        {
            messages.notice = None;
        }
    }

    /// Показывает подробности сообщения `title`: вывод - в окошке, журнал - вкладкой.
    fn show_detail(&mut self, title: Wording, detail: Detail, cx: &mut Cx<Self>) {
        match detail {
            Detail::Output { text, .. } => self.show_output(ShownOutput::new(title, text), cx),
            Detail::Journal => {
                let query = Query::new(WorkQueue::Reads, |system| system.journal());
                cx.query(query.in_slot(JOURNAL), |answer| {
                    StatusMsg::JournalFound(match answer {
                        Answer::Cached(path) | Answer::Fresh(path) => path,
                        Answer::Failed => None,
                    })
                });
            }
        }
    }

    fn open_journal(&mut self, path: Option<PathBuf>, cx: &mut Cx<Self>) {
        let Some(path) = path else {
            return self.notify_own(Tone::Plain, UiText::NoHome, cx);
        };
        cx.send(TextsMsg::Open {
            path,
            at: None,
            params: OpenParams {
                show: true,
                ..OpenParams::default()
            },
        });
    }

    fn show_last_detail(&mut self, cx: &mut Cx<Self>) {
        match &self.last_detail {
            Some(last) => self.show_detail(last.title.clone(), last.detail.clone(), cx),
            None => self.notify_own(Tone::Plain, UiText::NoErrorDetails, cx),
        }
    }

    /// Открыт другой проект: действия из прежних сообщений достались бы ему.
    fn project_changed(&mut self, cx: &mut Cx<Self>) {
        let project = cx.read::<Project>(&()).cloned().unwrap_or_default();
        if project == self.project {
            return;
        }
        self.project = project;
        self.withdraw(|_| true, cx);
        self.output.remove(&(), cx);
        self.last_detail = None;
    }

    /// Сменились идущие работы. Новая убирает сообщения о том же деле, а начатая действием
    /// пользователя - и сообщение строки: о только что сделанном оно видно и рядом с работой, которую
    /// сделанное вызвало.
    fn works_changed(&mut self, cx: &mut Cx<Self>) {
        let views = cx.views();
        let started = works(&views).filter(|work| !self.works.contains(&work.id));
        let started: Vec<Origin> = started
            .map(|work| Origin::new(work.id.component, work.label))
            .collect();
        self.works = works(&views).map(|work| work.id).collect();
        self.withdraw(|origin| started.contains(origin), cx);
        if !started.is_empty() && self.is_notice_past {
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
        let notice = views.read::<BarNotice>(&()).and_then(Option::as_ref);
        let notice_text = notice.map(|notice| notice.text.to_string());
        let view = StatusBarView {
            parts: shown_parts(views).map(|(_, part)| part).collect(),
            notice: notice
                .zip(notice_text.as_deref())
                .map(|(notice, text)| StatusNotice {
                    text,
                    tone: notice.tone,
                    is_clickable: notice.detail.is_some(),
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

    /// Подсказка сообщения: что откроет нажатие. Обрезанному подсказка с полным текстом нужнее.
    fn detail_tooltip(
        &self,
        anchor: Rect,
        now: Instant,
        views: &ViewReader,
    ) -> Option<TooltipContent> {
        let label = views.read::<BarNotice>(&())?.as_ref()?.detail?;
        let bar = views.place(&STATUS_AREA)?.1.rect;
        let is_whole = self.with_bar(bar, now, views, |_, layout| layout.is_notice_whole());

        is_whole.then(|| TooltipContent {
            text: TooltipText::Text(t(label).into()),
            anchor,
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
                let messages = self.messages.get(&());
                let notice = messages.and_then(|messages| messages.notice.as_ref());
                let shown = notice.and_then(|it| Some((it.text.clone(), it.detail.clone()?)));
                if let Some((title, detail)) = shown {
                    self.show_detail(title, detail, cx);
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
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Project,
        ViewTypeId::QueryWorks,
        ViewTypeId::Works,
    ];
    type Msg = StatusMsg;
    type Event = StatusEvent;

    fn handle(&mut self, msg: StatusMsg, cx: &mut Cx<Self>) {
        match msg {
            StatusMsg::Notify(notice) => self.notify(notice, cx),
            StatusMsg::Withdraw(origin) => self.withdraw(|it| *it == origin, cx),
            StatusMsg::ShowOutput(shown) => self.show_output(shown, cx),
            StatusMsg::ShowLastDetail => self.show_last_detail(cx),
            StatusMsg::JournalFound(path) => self.open_journal(path, cx),
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            // В самой строке открывают подробности сообщения. Ответ окошку поверх затемнения может
            // начать новую работу, но сам - ещё не другое дело: ошибка остаётся.
            Event::Exec(ExecEvent::UserInput(input))
                if input.is_action_beyond(ComponentId::Status) =>
            {
                self.is_notice_past = true;
                if input.uncovered_area.is_some() && self.notice_ends_at.is_none() {
                    self.clear_notice(cx);
                }
            }
            Event::Exec(ExecEvent::ComponentPanicked(_) | ExecEvent::InternalError) => {
                self.notify_internal_error(cx);
            }
            Event::Exec(ExecEvent::RescueFailed) => {
                self.notify_own(Tone::Error, UiText::CopyNotWritten, cx);
            }
            Event::Exec(ExecEvent::ActionRefused(reason)) => {
                self.notify_own(Tone::Plain, *reason, cx);
            }
            _ => {}
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Project(()) => self.project_changed(cx),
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
            _ if *area == AreaId::Toasts => self.toast_input(input, cx),
            _ if *area == AreaId::Output => self.output_input(input, cx),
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
        match area {
            AreaId::Toasts => return self.toast_hit_test(at, views),
            AreaId::Output => return self.output_hit_test(at, views),
            _ => {}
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
            Some((StatusSpot::Notice, anchor)) => HitInfo {
                spot: HitSpot::Notice,
                cursor_icon: CursorIcon::Pointer,
                tooltip: self.detail_tooltip(anchor, now, views),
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
            AreaId::Toasts => self.toast_paint(rect, (style, views), out),
            AreaId::Output => self.output_paint(rect, now, (style, views), out),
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

        let output = self.output_deadline(now).map(|at| Deadline {
            at,
            redraw: RedrawNeed::UntilDeadline,
            name: OUTPUT_DEADLINE,
        });

        Deadline::nearest([spinner, notice, output])
    }

    /// Убирает все сообщения и окошко.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Status {
            messages: std::mem::take(&mut self.messages),
            toasts: std::mem::take(&mut self.toasts),
            output: std::mem::take(&mut self.output),
            project: std::mem::take(&mut self.project),
            works: std::mem::take(&mut self.works),
            ..Status::default()
        };
        self.withdraw(|_| true, cx);
        self.output.remove(&(), cx);
    }
}
