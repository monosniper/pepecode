//! Строка статуса: сообщение, значок идущей работы, сведения о показанном тексте, список языков
//! над ней и уведомление о правиле языка.

mod bar;
mod languages;
pub mod msg;
mod rule_toast;
pub mod view;
mod work_log;

use std::{path::PathBuf, time::Instant};

use bar::Bar;
use languages::{FileLanguageList, LANGUAGES_AREA};
use msg::{StatusEvent, StatusMsg};
use pepe_lib::infra::{log, panics::internal_error};
use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        parts::{Painter, Tone},
    },
    text::{Phrase, UiText, t},
};
use rule_toast::{RULE_TOAST, RuleToast};
use view::{
    NOTICE_LIFETIME, Notice, NoticeView, RULE_TOAST_TIME, STATUS_AREA, next_spinner_frame,
    shown_work, spinner_frame, works,
};
use work_log::LoggedWork;

use crate::{
    disk::{
        msg::{DiskEvent, DiskMsg, SaveFailure},
        view::PendingWrite,
    },
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, ExecEvent, RedrawNeed,
        TrackedMap, TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::{
            Action, Button, CursorIcon, HitInfo, HitSpot, Input, PointerCapture, TooltipContent,
            TooltipText,
        },
        view::{Area, AreaId, AreaKind, AreaView, Place, PlaceId, Point, Rect, WorkId},
        views_from_state,
    },
    highlighting::msg::HighlightingEvent,
    texts::msg::{OpenParams, TextsEvent, TextsMsg},
    unsaved_changes::view::{ExitPending, ExitPendingView},
    updates::msg::UpdatesMsg,
};

const SPINNER_DEADLINE: &str = "кадр знака работы";
const NOTICE_DEADLINE: &str = "конец сообщения";
const TOAST_DEADLINE: &str = "конец уведомления о правиле";
const LIST_DEADLINE: &str = "движение списка языков";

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
    /// Раскрытый список языков показанного файла.
    languages: TrackedMap<FileLanguageList>,
    /// Уведомление о добавленном правиле языка.
    rule_toast: TrackedMap<RuleToast>,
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
    languages: FileLanguageList[id: ()] => {
        Area(LANGUAGES_AREA),
        Place(PlaceId { area: LANGUAGES_AREA, .. }) = PlaceId::self_placed(LANGUAGES_AREA),
    }
    rule_toast: RuleToast[id: ()] => {
        Area(RULE_TOAST),
        Place(PlaceId { area: RULE_TOAST, .. }) = PlaceId::self_placed(RULE_TOAST),
    }
} }

impl ComputeView<Notice> for StatusMessages {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Option<NoticeView> {
        let exit_notice = views.read::<ExitPending>(&()).map(|awaited| NoticeView {
            text: t(match awaited {
                ExitPendingView::Files => UiText::WindowClosesAfterSave,
                ExitPendingView::Git => UiText::WindowClosesAfterGit,
            })
            .into(),
            tone: Tone::Plain,
        });
        let write_failure = || {
            let (path, failure) = self.save_failures.first()?;
            let first = failure.of(path).text;
            let text = match self.save_failures.len() {
                1 => first.to_string(),
                count => {
                    let first = first.into();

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
            languages: TrackedMap::default(),
            rule_toast: TrackedMap::default(),
            write_failures: Vec::new(),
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

    /// Все записи кончились: их ошибки сменяют прежние.
    fn writes_finished(&mut self, cx: &mut Cx<Self>) {
        let write_failures = std::mem::take(&mut self.write_failures);
        if let Some(messages) = self.messages.get_mut(&(), cx) {
            messages.save_failures = write_failures;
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

    /// Собирает строку на месте `rect` и передаёт её в `callback`.
    fn with_bar<R>(
        &self,
        rect: Rect,
        now: Instant,
        views: &ViewReader,
        callback: impl FnOnce(&Bar) -> R,
    ) -> R {
        let spinner_frame = spinner_frame(self.indicator_since.unwrap_or(now), now) as usize;
        let notice = views.read::<Notice>(&()).and_then(Option::as_ref);
        let work = shown_work(views).map(|work| (work, spinner_frame));

        Bar::with(rect.area(), notice, work, views, callback)
    }
}

impl Component for Status {
    const ID: ComponentId = ComponentId::Status;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::PendingWrite,
        ViewTypeId::QueryWorks,
        ViewTypeId::Works,
        ViewTypeId::ShownFiles,
        ViewTypeId::Text,
    ];
    type Msg = StatusMsg;
    type Event = StatusEvent;

    fn handle(&mut self, msg: StatusMsg, cx: &mut Cx<Self>) {
        match msg {
            StatusMsg::Clear => self.clear_notice(cx),
            StatusMsg::RuleAdded(added_rule) => self.show_added_rule(added_rule, cx),
            StatusMsg::LanguagePasted(clipboard) => self.language_pasted(clipboard, cx),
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
            Event::Disk(DiskEvent::Written {
                path,
                failure: Some(failure),
            }) => {
                failure.of(path).log_detail();
                self.write_failures.push((path.clone(), failure.clone()));
            }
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
            ViewId::QueryWorks(()) | ViewId::Works(_) => {
                self.works_changed(cx);
                let shown_at = shown_work(&cx.views()).map(|_| cx.now);
                self.indicator_since =
                    shown_at.map(|shown_at| self.indicator_since.unwrap_or(shown_at));
                if log::is_debug() {
                    self.log_work(cx.now, &cx.views());
                }
            }
            ViewId::ShownFiles(()) | ViewId::Text(_) => self.sync_languages(cx),
            _ => {}
        }
    }

    /// Нажатие на сообщение о внутренней ошибке открывает журнал, на язык - список языков, на
    /// кодировку - её меню, на метку об обновлении - его плашку.
    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match area {
            AreaId::FileLanguages => return self.languages_input(input, cx),
            AreaId::Toasts => return self.rule_toast_input(input, cx),
            _ => {}
        }
        let Input::Pointer {
            button: Button::Left,
            spot,
            ..
        } = input
        else {
            return;
        };
        if spot == HitSpot::Language {
            return self.open_languages(cx);
        }
        if spot == HitSpot::Encoding {
            let bar_rect = cx.views().place(&STATUS_AREA).map(|(_, place)| place.rect);
            let item_rect = bar_rect.and_then(|rect| {
                self.with_bar(rect, cx.now, &cx.views(), |bar| bar.item_rect(spot))
            });
            if let Some(rect) = item_rect {
                let at = Point {
                    x: rect.x,
                    y: rect.y + cx.style().line() as f64,
                };
                cx.send(DiskMsg::Encoding { at });
            }
            return;
        }
        if spot == HitSpot::StopWork {
            if let Some(work) = shown_work(&cx.views()).filter(|work| work.can_stop) {
                cx.emit(StatusEvent::StopChosen(work.id));
            }
            return;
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

    fn hit_test(
        &self,
        area: &AreaId,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        match area {
            AreaId::FileLanguages => return self.languages_hit_test(at, now, views),
            AreaId::Toasts => return self.rule_toast_hit_test(at, views),
            _ => {}
        }
        let bar_rect = views.place(&STATUS_AREA).map(|(_, place)| place.rect);
        let spot = bar_rect.and_then(|rect| {
            self.with_bar(rect, now, views, |bar| {
                let spot = bar.hit_spot(at)?;

                Some((spot, bar.item_rect(spot)))
            })
        });

        let hit_info = match spot {
            // Ход работы только показывает: останавливает её крестик.
            Some((HitSpot::WorkIndicator, _)) => HitInfo {
                spot: HitSpot::WorkIndicator,
                ..HitInfo::default()
            },
            Some((HitSpot::StopWork, place)) => HitInfo {
                spot: HitSpot::StopWork,
                cursor_icon: CursorIcon::Pointer,
                keeps_focus: true,
                tooltip: place.map(|anchor| TooltipContent {
                    text: TooltipText::Text(t(UiText::StopWork).into()),
                    anchor,
                }),
                ..HitInfo::default()
            },
            // Если список языков или меню кодировки уже открыты, нажатие туда же закрывает их.
            Some((spot, _)) => HitInfo {
                action: matches!(spot, HitSpot::Language | HitSpot::Encoding)
                    .then_some(Action::Menu),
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
        area: &AreaId,
        rect: Rect,
        now: Instant,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        match area {
            AreaId::FileLanguages => self.languages_paint(now, (style, views), out),
            AreaId::Toasts => self.rule_toast_paint(rect, (style, views), out),
            _ => self.with_bar(rect, now, views, |bar| bar.paint(out)),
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
        let list = self.languages_animation_end(now).map(|at| Deadline {
            at,
            redraw: RedrawNeed::UntilDeadline,
            name: LIST_DEADLINE,
        });

        Deadline::nearest([spinner, notice, toast, list])
    }

    /// Убирает сообщение; ошибки записей остаются.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Status {
            messages: std::mem::take(&mut self.messages),
            write_failures: std::mem::take(&mut self.write_failures),
            journal: self.journal.take(),
            works: std::mem::take(&mut self.works),
            ..Status::default()
        };
        self.clear_notice(cx);
    }
}
