//! Строка статуса: сообщение, знак работы, сведения о показанном тексте.

mod bar;
pub mod msg;
pub mod view;

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use bar::Bar;
use msg::StatusMsg;
use pepe_lib::infra::guard::NOTICE;
use pepe_ui::{
    draw::{Display, Look, pen::Tone},
    text::{Phrase, Text as Label, t},
};
use view::{Notice, NoticeView, STATUS, lit};

use crate::{
    disk::{
        msg::{DiskEvent, DiskMsg},
        view::PendingWrite,
    },
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, ExecEvent, RedrawNeed,
        TrackedMap, TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{Action, Button, Cursor, HitInfo, Input, InputSource},
        view::{Area, AreaId, AreaKind, AreaView, Point, Rect},
        views_from_state,
    },
    guard::view::ExitPending,
    parse::msg::ParseEvent,
    texts::msg::{How, TextsEvent, TextsMsg},
};

/// Время одного кадра вращающегося знака работы.
const SPIN: Duration = Duration::from_millis(120);

const SPIN_DEADLINE: &str = "кадр знака работы";

/// Что сказать: сообщение важнее отказа записи, а он стоит, пока записи не удадутся.
#[derive(Default)]
struct Said {
    notice: Option<NoticeView>,
    unsaved: Option<String>,
}

/// Область строки.
struct Zone;

pub struct Status {
    said: TrackedMap<Said>,
    zone: TrackedMap<Zone>,
    /// Отказы идущих записей.
    failures: Vec<String>,
    /// С какого времени без перерыва горит какой-нибудь знак: по нему знак вращается.
    since: Option<Instant>,
    journal: Option<PathBuf>,
    /// Сообщение - о сбое последнего действия: команда тексту от него же его не снимает.
    fell: bool,
}

views_from_state! { Status {
    said: Said[id: ()] => { Notice(id) }
    zone: Zone[id: ()] => { Area(STATUS) }
} }

impl ComputeView<Notice> for Said {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> Option<NoticeView> {
        let closing = seen.read::<ExitPending>(&()).map(|()| NoticeView {
            text: t(Label::WindowClosesAfterSave).into(),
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

impl ComputeView<Area> for Zone {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Pane)
    }
}

impl Default for Status {
    fn default() -> Self {
        Status {
            said: TrackedMap::with_initial([((), Said::default())]),
            zone: TrackedMap::with_initial([((), Zone)]),
            failures: Vec::new(),
            since: None,
            journal: None,
            fell: false,
        }
    }
}

impl Status {
    fn say(&mut self, text: String, tone: Tone, cx: &mut Cx<Self>) {
        log!("сообщение: {text}");
        self.fell = false;
        if let Some(said) = self.said.get_mut(&(), cx) {
            said.notice = Some(NoticeView { text, tone });
        }
    }

    fn hush(&mut self, cx: &mut Cx<Self>) {
        let said = self.said.get(&()).is_some_and(|said| said.notice.is_some());
        if said && let Some(said) = self.said.get_mut(&(), cx) {
            said.notice = None;
        }
    }

    /// Записи кончились: их отказы - одной строкой, без отказов прежний снят.
    fn written(&mut self, cx: &mut Cx<Self>) {
        let failures = std::mem::take(&mut self.failures);
        let unsaved = match &failures[..] {
            [] => None,
            [only] => Some(only.clone()),
            [first, ..] => {
                let count = failures.len();

                Some(Phrase::NotWrittenFiles { first, count }.to_string())
            }
        };
        if let Some(said) = self.said.get_mut(&(), cx) {
            said.unsaved = unsaved;
        }
    }

    /// Который кадр вращения знака идёт в `now`.
    fn turn(&self, now: Instant) -> u32 {
        let spent = now.saturating_duration_since(self.since.unwrap_or(now));

        (spent.as_millis() / SPIN.as_millis()) as u32
    }

    /// Строка в месте `rect`.
    fn bar<'a>(&self, rect: Rect, now: Instant, seen: &ViewReader<'a>) -> Bar<'a> {
        let turn = self.turn(now) as usize;
        let notice = seen.read::<Notice>(&()).and_then(Option::as_ref);

        Bar::new(rect.area(), notice, lit(seen).map(|lit| (lit, turn)), seen)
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
            StatusMsg::Show(text) => self.say(text, Tone::Plain, cx),
            StatusMsg::Fail(text) => self.say(text, Tone::Error, cx),
            StatusMsg::Done(text) => self.say(text, Tone::Done, cx),
            StatusMsg::Journal(path) => self.journal = Some(path),
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::UserInput(_)) => self.fell = false,
            Event::Texts(TextsEvent::Ran { aimed: false, .. } | TextsEvent::Saving)
                if !self.fell =>
            {
                self.hush(cx);
            }
            Event::Exec(ExecEvent::ComponentPanicked(_) | ExecEvent::InternalError) => {
                self.say(NOTICE.into(), Tone::Error, cx);
                self.fell = true;
            }
            Event::Exec(ExecEvent::ActionRefused(why)) => self.say(t(*why).into(), Tone::Plain, cx),
            Event::Parse(ParseEvent::Failed(text)) => self.say(text.clone(), Tone::Error, cx),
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
                self.written(cx)
            }
            ViewId::WorkIndicators(()) | ViewId::Activity(_) => {
                let lit = lit(&cx.views()).map(|_| cx.now);
                self.since = lit.map(|now| self.since.unwrap_or(now));
            }
            _ => {}
        }
    }

    /// Сообщение о внутренней ошибке открывает журнал, кодировка - своё меню под собой.
    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let Input::Pointer {
            button: Button::Left,
            source,
            ..
        } = input
        else {
            return;
        };
        if source == InputSource::Encoding {
            let place = cx.views().place(&STATUS).map(|(_, place)| place.rect);
            let corner = place.and_then(|rect| self.bar(rect, cx.now, &cx.views()).corner(source));
            if let Some(mut at) = corner {
                at.y += cx.look().line() as f64;
                cx.send(DiskMsg::Encoding { at });
            }
            return;
        }
        if source != InputSource::Notice {
            return;
        }
        if let Some(path) = self.journal.clone() {
            let how = How {
                show: true,
                ..How::default()
            };
            cx.send(TextsMsg::Open {
                path,
                at: None,
                how,
            });
        }
    }

    fn hit_test(&self, _: &AreaId, at: Point, now: Instant, seen: &ViewReader) -> Option<HitInfo> {
        let place = seen.place(&STATUS).map(|(_, place)| place.rect);
        let spot = place.and_then(|rect| self.bar(rect, now, seen).under(at));

        let under = match spot {
            // Нажатие на кодировку при её меню закрывает его.
            Some(source) => HitInfo {
                action: (source == InputSource::Encoding).then_some(Action::Menu),
                cursor: Cursor::Pointer,
                source,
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
        _: &Look,
        seen: &ViewReader,
        out: &mut Display,
    ) {
        self.bar(rect, now, seen).paint(out);
    }

    /// Знак с процентами не вращается.
    fn next_deadline(&self, now: Instant, seen: &ViewReader) -> Option<Deadline> {
        lit(seen).filter(|lit| lit.percent.is_none())?;

        Some(Deadline {
            at: self.since? + SPIN * (self.turn(now) + 1),
            redraw: RedrawNeed::AtDeadline,
            name: SPIN_DEADLINE,
        })
    }

    /// Сообщение снято; отказы записей остаются.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Status {
            said: std::mem::take(&mut self.said),
            failures: std::mem::take(&mut self.failures),
            journal: self.journal.take(),
            ..Status::default()
        };
        self.hush(cx);
    }
}
