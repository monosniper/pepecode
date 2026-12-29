//! Строка статуса: сообщение, значок идущей работы, сведения о показанном тексте.

mod bar;
pub mod msg;
pub mod view;
mod work_log;

use std::{path::PathBuf, time::Instant};

use bar::Bar;
use msg::StatusMsg;
use pepe_lib::infra::{log, panics::internal_error};
use pepe_ui::{
    draw::{DrawList, UiStyle, parts::Tone},
    text::{Phrase, UiText, t},
};
use view::{Notice, NoticeView, SPINNER_INTERVAL, STATUS_AREA, current_indicator};
use work_log::LoggedWork;

use crate::{
    disk::{
        msg::{DiskEvent, DiskMsg, SaveFailure},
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
    updates::msg::UpdatesMsg,
    vcs::msg::VcsMsg,
};

const SPINNER_DEADLINE: &str = "кадр знака работы";

/// Что показать: сообщение, а если его нет - неудавшуюся запись. Она видна, пока записи не
/// удадутся.
#[derive(Default)]
struct StatusMessages {
    notice: Option<NoticeView>,
    save_failures: Vec<(PathBuf, SaveFailure)>,
}

struct StatusArea;

pub struct Status {
    messages: TrackedMap<StatusMessages>,
    area: TrackedMap<StatusArea>,
    /// Ошибки записей, которые ещё идут.
    write_failures: Vec<(PathBuf, SaveFailure)>,
    /// С какого времени без перерыва показан значок работы: от него считаются кадры вращения.
    indicator_since: Option<Instant>,
    journal: Option<PathBuf>,
    /// Показанная работа, о которой сказано в журнале; только в режиме отладки.
    logged_work: Option<LoggedWork>,
    /// Показано сообщение о внутренней ошибке: команда из того же действия, что её вызвало,
    /// сообщения не убирает.
    shows_internal_error: bool,
}

views_from_state! { Status {
    messages: StatusMessages[id: ()] => { Notice(id) }
    area: StatusArea[id: ()] => { Area(STATUS_AREA) }
} }

impl ComputeView<Notice> for StatusMessages {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Option<NoticeView> {
        let exit_notice = views.read::<ExitPending>(&()).map(|()| NoticeView {
            text: t(UiText::WindowClosesAfterSave).into(),
            tone: Tone::Plain,
        });
        let write_failure = || {
            let (path, failure) = self.save_failures.first()?;
            let first = failure.text(path);
            let text = match self.save_failures.len() {
                1 => first,
                count => {
                    let first = &first;

                    Phrase::NotWrittenFiles { first, count }.to_string()
                }
            };
            let tone = Tone::Error;

            Some(NoticeView { text, tone })
        };

        exit_notice
            .or_else(|| self.notice.clone())
            .or_else(write_failure)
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
            write_failures: Vec::new(),
            indicator_since: None,
            journal: None,
            logged_work: None,
            shows_internal_error: false,
        }
    }
}

impl Status {
    fn show_notice(&mut self, text: String, tone: Tone, cx: &mut Cx<Self>) {
        log!("сообщение: {text}");
        self.shows_internal_error = false;
        if let Some(messages) = self.messages.get_mut(&(), cx) {
            messages.notice = Some(NoticeView { text, tone });
        }
    }

    fn clear_notice(&mut self, cx: &mut Cx<Self>) {
        let has_notice = self
            .messages
            .get(&())
            .is_some_and(|messages| messages.notice.is_some());
        if has_notice && let Some(messages) = self.messages.get_mut(&(), cx) {
            messages.notice = None;
        }
    }

    /// Все записи кончились: их ошибки сменяют прежние.
    fn writes_finished(&mut self, cx: &mut Cx<Self>) {
        let write_failures = std::mem::take(&mut self.write_failures);
        if let Some(messages) = self.messages.get_mut(&(), cx) {
            messages.save_failures = write_failures;
        }
    }

    /// Номер кадра вращения значка в момент `now`.
    fn spinner_frame(&self, now: Instant) -> u32 {
        let elapsed = now.saturating_duration_since(self.indicator_since.unwrap_or(now));

        (elapsed.as_millis() / SPINNER_INTERVAL.as_millis()) as u32
    }

    fn bar<'a>(&self, rect: Rect, now: Instant, views: &ViewReader<'a>) -> Bar<'a> {
        let spinner_frame = self.spinner_frame(now) as usize;
        let notice = views.read::<Notice>(&()).and_then(Option::as_ref);

        Bar::new(
            rect.area(),
            notice,
            current_indicator(views).map(|indicator| (indicator, spinner_frame)),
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
            StatusMsg::Clear => self.clear_notice(cx),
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
            Event::Disk(DiskEvent::Written {
                path,
                failure: Some(failure),
            }) => self.write_failures.push((path.clone(), failure.clone())),
            _ => {}
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::PendingWrite(_) if cx.ids::<PendingWrite>().next().is_none() => {
                self.writes_finished(cx)
            }
            // Файл пишется снова: чем кончится эта запись, важнее прежней ошибки.
            ViewId::PendingWrite(path) if cx.read::<PendingWrite>(path).is_some() => {
                self.write_failures
                    .retain(|(failed_path, _)| failed_path != path);
            }
            ViewId::WorkIndicators(()) | ViewId::Activity(_) => {
                let shown_at = current_indicator(&cx.views()).map(|_| cx.now);
                self.indicator_since =
                    shown_at.map(|shown_at| self.indicator_since.unwrap_or(shown_at));
                if log::is_debug() {
                    self.log_work(cx.now, &cx.views());
                }
            }
            _ => {}
        }
    }

    /// Нажатие на сообщение о внутренней ошибке открывает журнал, на кодировку - её меню, на метку
    /// об обновлении - его плашку.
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
            let bar_rect = cx.views().place(&STATUS_AREA).map(|(_, place)| place.rect);
            let corner = bar_rect.and_then(|rect| self.bar(rect, cx.now, &cx.views()).corner(spot));
            if let Some(mut point) = corner {
                point.y += cx.style().line() as f64;
                cx.send(DiskMsg::Encoding { at: point });
            }
            return;
        }
        if spot == HitSpot::WorkIndicator {
            return cx.send(VcsMsg::StopWrite);
        }
        if spot == HitSpot::UpdateMark {
            return cx.send(UpdatesMsg::ToggleCard);
        }
        if spot != HitSpot::Notice {
            return;
        }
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

    fn hit_test(&self, _: &AreaId, at: Point, now: Instant, views: &ViewReader) -> Option<HitInfo> {
        let bar_rect = views.place(&STATUS_AREA).map(|(_, place)| place.rect);
        let spot = bar_rect.and_then(|rect| self.bar(rect, now, views).hit_spot(at));

        let hit_info = match spot {
            // Если меню кодировки уже открыто, нажатие на неё закрывает его.
            Some(spot) => HitInfo {
                action: (spot == HitSpot::Encoding).then_some(Action::Menu),
                cursor_icon: CursorIcon::Pointer,
                spot,
                ..HitInfo::default()
            },
            None => HitInfo::default(),
        };

        Some(hit_info.with_wheel_to_text())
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

    /// Когда показать следующий кадр значка; значок с процентами не вращается.
    fn next_deadline(&self, now: Instant, views: &ViewReader) -> Option<Deadline> {
        current_indicator(views).filter(|indicator| indicator.percent.is_none())?;

        Some(Deadline {
            at: self.indicator_since? + SPINNER_INTERVAL * (self.spinner_frame(now) + 1),
            redraw: RedrawNeed::AtDeadline,
            name: SPINNER_DEADLINE,
        })
    }

    /// Убирает сообщение; ошибки записей остаются.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Status {
            messages: std::mem::take(&mut self.messages),
            write_failures: std::mem::take(&mut self.write_failures),
            journal: self.journal.take(),
            ..Status::default()
        };
        self.clear_notice(cx);
    }
}
