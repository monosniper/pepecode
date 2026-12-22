//! Строка статуса: сообщение, значок работы, сведения о показанном тексте.

mod bar;
pub mod msg;
pub mod view;

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use bar::Bar;
use msg::StatusMsg;
use pepe_lib::infra::panics::NOTICE;
use pepe_ui::{
    draw::{DrawList, UiStyle, parts::Tone},
    text::{Phrase, UiText, t},
};
use view::{Notice, NoticeView, STATUS_AREA, current_indicator};

use crate::{
    disk::{
        msg::{DiskEvent, DiskMsg},
        view::PendingWrite,
    },
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, ExecEvent, RedrawNeed,
        TrackedMap, TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{Action, Button, CursorIcon, HitInfo, HitSpot, Input},
        view::{Area, AreaId, AreaKind, AreaView, Point, Rect},
        views_from_state,
    },
    highlighting::msg::HighlightingEvent,
    texts::msg::{OpenParams, TextsEvent, TextsMsg},
    unsaved_changes::view::ExitPending,
};

/// Время одного кадра вращающегося значка работы.
const SPINNER_INTERVAL: Duration = Duration::from_millis(120);

const SPINNER_DEADLINE: &str = "кадр знака работы";

/// Что сказать: сообщение важнее отказа записи, а он стоит, пока записи не удадутся.
#[derive(Default)]
struct StatusMessages {
    notice: Option<NoticeView>,
    unsaved: Option<String>,
}

/// Область строки.
struct StatusArea;

pub struct Status {
    messages: TrackedMap<StatusMessages>,
    area: TrackedMap<StatusArea>,
    /// Отказы идущих записей.
    failures: Vec<String>,
    /// С какого времени без перерыва показан какой-нибудь значок работы: по нему значок вращается.
    indicator_since: Option<Instant>,
    journal: Option<PathBuf>,
    /// Сообщение - о сбое последнего действия: команда тексту от него же его не убирает.
    shows_internal_error: bool,
}

views_from_state! { Status {
    messages: StatusMessages[id: ()] => { Notice(id) }
    area: StatusArea[id: ()] => { Area(STATUS_AREA) }
} }

impl ComputeView<Notice> for StatusMessages {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Option<NoticeView> {
        let closing = views.read::<ExitPending>(&()).map(|()| NoticeView {
            text: t(UiText::WindowClosesAfterSave).into(),
            tone: Tone::Plain,
        });
        let unsaved = || {
            let text = self.unsaved.clone()?;
            let tone = Tone::Error;

            Some(NoticeView { text, tone })
        };

        closing.or_else(|| self.notice.clone()).or_else(unsaved)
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
            failures: Vec::new(),
            indicator_since: None,
            journal: None,
            shows_internal_error: false,
        }
    }
}

impl Status {
    fn show_notice(&mut self, text: String, tone: Tone, cx: &mut Cx<Self>) {
        log!("сообщение: {text}");
        self.shows_internal_error = false;
        if let Some(said) = self.messages.get_mut(&(), cx) {
            said.notice = Some(NoticeView { text, tone });
        }
    }

    fn clear_notice(&mut self, cx: &mut Cx<Self>) {
        let said = self
            .messages
            .get(&())
            .is_some_and(|said| said.notice.is_some());
        if said && let Some(said) = self.messages.get_mut(&(), cx) {
            said.notice = None;
        }
    }

    /// Записи кончились: их отказы - одной строкой, без отказов прежний убран.
    fn writes_finished(&mut self, cx: &mut Cx<Self>) {
        let failures = std::mem::take(&mut self.failures);
        let unsaved = match &failures[..] {
            [] => None,
            [only] => Some(only.clone()),
            [first, ..] => {
                let count = failures.len();

                Some(Phrase::NotWrittenFiles { first, count }.to_string())
            }
        };
        if let Some(said) = self.messages.get_mut(&(), cx) {
            said.unsaved = unsaved;
        }
    }

    /// Который кадр вращения значка идёт в `now`.
    fn spinner_frame(&self, now: Instant) -> u32 {
        let spent = now.saturating_duration_since(self.indicator_since.unwrap_or(now));

        (spent.as_millis() / SPINNER_INTERVAL.as_millis()) as u32
    }

    /// Строка в месте `rect`.
    fn bar<'a>(&self, rect: Rect, now: Instant, views: &ViewReader<'a>) -> Bar<'a> {
        let turn = self.spinner_frame(now) as usize;
        let notice = views.read::<Notice>(&()).and_then(Option::as_ref);

        Bar::new(
            rect.area(),
            notice,
            current_indicator(views).map(|hovered| (hovered, turn)),
            views,
        )
    }
}

impl Component for Status {
    const ID: ComponentId = ComponentId::Status;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::PendingWrite,
        ViewTypeId::WorkIndicators,
        ViewTypeId::Activity,
    ];
    type Msg = StatusMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: StatusMsg, cx: &mut Cx<Self>) {
        match msg {
            StatusMsg::Show(text) => self.show_notice(text, Tone::Plain, cx),
            StatusMsg::Fail(text) => self.show_notice(text, Tone::Error, cx),
            StatusMsg::Done(text) => self.show_notice(text, Tone::Done, cx),
            StatusMsg::Journal(path) => self.journal = Some(path),
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::UserInput(_)) => self.shows_internal_error = false,
            Event::Texts(TextsEvent::CommandDone { is_jump: false, .. } | TextsEvent::Saving)
                if !self.shows_internal_error =>
            {
                self.clear_notice(cx);
            }
            Event::Exec(ExecEvent::ComponentPanicked(_) | ExecEvent::InternalError) => {
                self.show_notice(NOTICE.into(), Tone::Error, cx);
                self.shows_internal_error = true;
            }
            Event::Exec(ExecEvent::ActionRefused(why)) => {
                self.show_notice(t(*why).into(), Tone::Plain, cx)
            }
            Event::Highlighting(HighlightingEvent::Failed(text)) => {
                self.show_notice(text.clone(), Tone::Error, cx)
            }
            Event::Disk(DiskEvent::Written {
                failure: Some(text),
                ..
            }) => self.failures.push(text.clone()),
            _ => {}
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::PendingWrite(_) if cx.ids::<PendingWrite>().next().is_none() => {
                self.writes_finished(cx)
            }
            ViewId::WorkIndicators(()) | ViewId::Activity(_) => {
                let hovered = current_indicator(&cx.views()).map(|_| cx.now);
                self.indicator_since = hovered.map(|now| self.indicator_since.unwrap_or(now));
            }
            _ => {}
        }
    }

    /// Сообщение о внутренней ошибке открывает журнал, кодировка - своё меню под собой.
    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let Input::Pointer {
            button: Button::Left,
            spot,
            ..
        } = input
        else {
            return;
        };
        if spot == HitSpot::Encoding {
            let place = cx.views().place(&STATUS_AREA).map(|(_, place)| place.rect);
            let corner = place.and_then(|rect| self.bar(rect, cx.now, &cx.views()).corner(spot));
            if let Some(mut at) = corner {
                at.y += cx.style().line() as f64;
                cx.send(DiskMsg::Encoding { at });
            }
            return;
        }
        if spot != HitSpot::Notice {
            return;
        }
        if let Some(path) = self.journal.clone() {
            let how = OpenParams {
                show: true,
                ..OpenParams::default()
            };
            cx.send(TextsMsg::Open {
                path,
                at: None,
                how,
            });
        }
    }

    fn hit_test(&self, _: &AreaId, at: Point, now: Instant, views: &ViewReader) -> Option<HitInfo> {
        let place = views.place(&STATUS_AREA).map(|(_, place)| place.rect);
        let spot = place.and_then(|rect| self.bar(rect, now, views).under(at));

        let under = match spot {
            // Нажатие на кодировку при её меню закрывает его.
            Some(spot) => HitInfo {
                action: (spot == HitSpot::Encoding).then_some(Action::Menu),
                cursor_icon: CursorIcon::Pointer,
                spot,
                ..HitInfo::default()
            },
            None => HitInfo::default(),
        };

        Some(under.with_wheel_to_text())
    }

    fn paint(
        &self,
        _: &AreaId,
        rect: Rect,
        now: Instant,
        _: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        self.bar(rect, now, views).paint(out);
    }

    /// Значок с процентами не вращается.
    fn next_deadline(&self, now: Instant, views: &ViewReader) -> Option<Deadline> {
        current_indicator(views).filter(|hovered| hovered.percent.is_none())?;

        Some(Deadline {
            at: self.indicator_since? + SPINNER_INTERVAL * (self.spinner_frame(now) + 1),
            redraw: RedrawNeed::AtDeadline,
            name: SPINNER_DEADLINE,
        })
    }

    /// Сообщение убрано; отказы записей остаются.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Status {
            messages: std::mem::take(&mut self.messages),
            failures: std::mem::take(&mut self.failures),
            journal: self.journal.take(),
            ..Status::default()
        };
        self.clear_notice(cx);
    }
}
