//! Строка статуса: сообщение, знак работы, сведения о показанном тексте.

mod bar;
pub mod msg;
pub mod view;

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use pepe_lib::infra::guard::NOTICE;
use pepe_ui::{
    draw::{Display, Look},
    paint::Tone,
    text::{Phrase, Text as Label, t},
};

use crate::{
    disk::{msg::DiskEvent, view::Writing},
    exec::{
        Action, Component, Cx, Due, Event, ExecEvent, Family, Frames, KeyRef, Part, Reader, Seen,
        Tracked, View, feeds,
        input::{Button, Cursor, Input, Source, Under},
        view::{
            Activity, ActivityView, Area, AreaId, AreaKind, AreaRef, AreaView, Hot, Point, Rect,
            Working,
        },
    },
    guard::view::Quitting,
    parse::msg::ParseEvent,
    texts::msg::{How, TextsEvent, TextsMsg},
};
use bar::Bar;
use msg::StatusMsg;
use view::{Notice, NoticeView, STATUS};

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
    said: Tracked<Said>,
    zone: Tracked<Zone>,
    /// Отказы идущих записей.
    failures: Vec<String>,
    /// С какого времени без перерыва горит какой-нибудь знак: по нему знак вращается.
    since: Option<Instant>,
    journal: Option<PathBuf>,
    /// Сообщение, которое было видно в начале последнего действия: нажатие по нему приходит, когда
    /// оно снято.
    pressed: Option<NoticeView>,
}

feeds! { Status {
    said: Said[id: ()] => { Notice(id) }
    zone: Zone[id: ()] => { Area(STATUS) }
} }

impl View<Notice> for Said {
    fn view(&self, (): &(), seen: &mut Reader) -> Option<NoticeView> {
        let closing = seen.see::<Quitting>(&()).map(|()| NoticeView {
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

impl View<Area> for Zone {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView::plain(AreaKind::Pane)
    }
}

impl Default for Status {
    fn default() -> Self {
        Status {
            said: Tracked::starting([((), Said::default())]),
            zone: Tracked::starting([((), Zone)]),
            failures: Vec::new(),
            since: None,
            journal: None,
            pressed: None,
        }
    }
}

/// Горящий знак: наша работа или чужой процесс, что началось раньше.
fn lit(seen: &Seen) -> Option<ActivityView> {
    let ours = seen.see::<Working>(&()).into_iter().flatten();
    let ours = ours.map(|&(sign, since)| ActivityView {
        sign,
        since,
        percent: None,
    });
    let others = seen.ids::<Activity>();
    let others = others.filter_map(|part| seen.see::<Activity>(part).copied());

    ours.chain(others).min_by_key(|it| it.since)
}

impl Status {
    fn say(&mut self, text: String, tone: Tone, cx: &mut Cx<Self>) {
        log!("сообщение: {text}");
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
    fn bar<'a>(&self, rect: Rect, now: Instant, seen: &Seen<'a>) -> Bar<'a> {
        let turn = self.turn(now) as usize;
        let notice = seen.see::<Notice>(&()).and_then(Option::as_ref);

        Bar::new(rect.area(), notice, lit(seen).map(|lit| (lit, turn)), seen)
    }
}

/// Достаётся ли действие открытому окошку или меню: сообщения оно не снимает.
fn to_popup(action: &Action, seen: &Seen) -> bool {
    let part = Part::Popup;
    let open = |area| seen.see::<Area>(&AreaRef { part, area }).is_some();
    let over = || {
        let hot = seen.see::<Hot>(&()).and_then(|hot| hot.over.as_ref());

        hot.is_some_and(|(area, _)| area.part == part)
    };

    match action {
        Action::Press => over(),
        _ => open(AreaId::Modal) || open(AreaId::Menu),
    }
}

impl Component for Status {
    const PART: Part = Part::Status;
    const WATCHES: &'static [Family] = &[Family::Writing, Family::Working, Family::Activity];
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
            Event::Exec(ExecEvent::Acted(action @ (Action::Key | Action::Press))) => {
                self.pressed = cx.see::<Notice>(&()).cloned().flatten();
                if !to_popup(action, &cx.seen()) {
                    self.hush(cx);
                }
            }
            Event::Texts(TextsEvent::Jumped { to: Some(_), .. }) => self.hush(cx),
            Event::Exec(ExecEvent::Failed(_) | ExecEvent::Stumbled) => {
                self.say(NOTICE.into(), Tone::Error, cx);
            }
            Event::Exec(ExecEvent::Refused(why)) => self.say(t(*why).into(), Tone::Plain, cx),
            Event::Parse(ParseEvent::Failed(text)) => self.say(text.clone(), Tone::Error, cx),
            Event::Disk(DiskEvent::Written {
                failure: Some(text),
                ..
            }) => self.failures.push(text.clone()),
            _ => {}
        }
    }

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        match key {
            KeyRef::Writing(_) if cx.ids::<Writing>().next().is_none() => self.written(cx),
            KeyRef::Working(()) | KeyRef::Activity(_) => {
                let lit = lit(&cx.seen()).map(|_| cx.now);
                self.since = lit.map(|now| self.since.unwrap_or(now));
            }
            _ => {}
        }
    }

    /// Сообщение о внутренней ошибке открывает журнал.
    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let Input::Pointer {
            at,
            button: Button::Left,
            ..
        } = input
        else {
            return;
        };
        let seen = cx.seen();
        let Some((_, place)) = seen.place(&STATUS) else {
            return;
        };
        let bar = Bar::new(place.rect.area(), self.pressed.as_ref(), None, &seen);
        let spot = bar.under(at);
        if let (Some(Source::Notice), Some(path)) = (spot, self.journal.clone()) {
            let how = How {
                show: true,
                ..How::default()
            };
            cx.to(TextsMsg::Open {
                path,
                at: None,
                how,
            });
        }
    }

    fn under(&self, _: &AreaId, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
        let place = seen.place(&STATUS).map(|(_, place)| place.rect);
        let spot = place.and_then(|rect| self.bar(rect, now, seen).under(at));

        Some(match spot {
            Some(source) => Under {
                cursor: Cursor::Pointer,
                source,
                ..Under::default()
            },
            None => Under::default(),
        })
    }

    fn paint(
        &self,
        _: &AreaId,
        rect: Rect,
        now: Instant,
        _: &Look,
        seen: &Seen,
        out: &mut Display,
    ) {
        self.bar(rect, now, seen).paint(out);
    }

    /// Знак с процентами не вращается.
    fn next_deadline(&self, now: Instant, seen: &Seen) -> Option<Due> {
        lit(seen).filter(|lit| lit.percent.is_none())?;

        Some(Due {
            at: self.since? + SPIN * (self.turn(now) + 1),
            frames: Frames::Once,
            why: SPIN_DEADLINE,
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
