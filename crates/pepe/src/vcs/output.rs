//! Окошко с выводом git или хука: шапка с итогом, вывод, который листается, и действия.

use std::time::Instant;

use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        parts::{OutputLayout, OutputSpot, OutputWindow, Painter},
    },
    text::{UiText, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::Vcs;
use crate::{
    config::view::Style,
    exec::{
        ComponentId, ComputeView, Cx, Msg, TrackingReader, ViewReader,
        input::{Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction},
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, KeyHandling, Place, PlaceView, Point, Rect,
            Window,
        },
    },
    status::view::STATUS_AREA,
    widget::{
        list::{ListScroll, Rows},
        with_measuring_pen,
    },
};

pub(super) const OUTPUT_AREA: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::GitOutput,
};

const ACTIONS: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListFirst,
    KeyAction::ListLast,
    KeyAction::FocusNext,
    KeyAction::FocusPrev,
    KeyAction::ListAccept,
];

/// Действие окошка: надпись и сообщение, которое оно шлёт.
#[derive(Debug)]
pub struct OutputAction {
    pub label: UiText,
    pub make_msg: fn() -> Msg,
}

/// Что показать в окошке вывода.
#[derive(Debug)]
pub struct OutputState {
    pub title: String,
    pub detail: String,
    pub lines: Vec<String>,
    pub note: Option<UiText>,
    pub actions: Vec<OutputAction>,
}

impl OutputState {
    pub fn of_git(title: UiText, log: &str) -> Self {
        OutputState {
            title: t(title).into(),
            detail: String::new(),
            lines: log.lines().map(str::to_owned).collect(),
            note: None,
            actions: Vec::new(),
        }
    }
}

/// Открытое окошко.
pub(super) struct Output {
    state: OutputState,
    scroll: ListScroll,
    focus: Option<usize>,
}

impl Output {
    /// `now` - когда рисуют окошко: пока вывод листается, первая строка меняется.
    fn with<R>(&self, now: Option<Instant>, callback: impl FnOnce(&OutputWindow) -> R) -> R {
        let labels = self.state.actions.iter().map(|it| t(it.label).to_owned());
        let labels: Vec<String> = labels.collect();

        callback(&OutputWindow {
            title: &self.state.title,
            detail: &self.state.detail,
            lines: &self.state.lines,
            first_line: now.map_or(0, |now| self.scroll.drawn_top(now).round() as usize),
            note: self.state.note.map_or("", t),
            buttons: &labels,
            focus: self.focus,
        })
    }

    /// Раскладка в окне и высота строки статуса, над которой стоит окошко.
    fn layout(&self, painter: &Painter, views: &ViewReader) -> Option<(OutputLayout, f32)> {
        let window = views.read::<Window>(&())?;
        let status_top =
            (views.place(&STATUS_AREA)).map_or(window.height, |(_, place)| place.rect.y);
        let available = (window.width as f32, status_top as f32);
        let layout = self.with(None, |output| OutputLayout::new(painter, output, available));

        Some((layout, status_top as f32))
    }
}

impl ComputeView<Area> for Output {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Modal,
                accepts_text: false,
                sees_unhandled: false,
            }),
            takes_focus: true,
            actions: ACTIONS,
            ..AreaView::without_keys(AreaKind::Overlay {
                closes_on_outside_click: true,
                click_through: false,
            })
        }
    }
}

impl ComputeView<Place> for Output {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        views.read::<Window>(&());
        views.read::<Style>(&());
        views.place(&STATUS_AREA);
        let reader = views.views();
        let rect = with_measuring_pen(views.style(), views.fonts(), |painter| {
            let (layout, bottom) = self.layout(painter, &reader)?;

            Some(layout.place(painter, bottom))
        });

        rect.map_or(PlaceView::default(), |rect| Rect::from(rect).into())
    }
}

impl Vcs {
    pub(super) fn show_output(&mut self, state: OutputState, cx: &mut Cx<Self>) {
        let output = Output {
            state,
            scroll: ListScroll::default(),
            focus: None,
        };
        self.output.insert((), output, cx);
        cx.focus(OUTPUT_AREA);
    }

    /// Листает вывод на `lines` строк, не дальше краёв.
    fn scroll_output(&mut self, lines: f64, cx: &mut Cx<Self>) {
        let (rows, now) = (self.output_rows(cx), cx.now);
        if let Some(output) = self.output.get_mut(&(), cx) {
            output.scroll.scroll_by(lines, rows, now);
        }
    }

    fn output_rows(&self, cx: &Cx<Self>) -> Rows<'static> {
        Rows::Even {
            count: (self.output.get(&())).map_or(0, |output| output.state.lines.len()),
            page: self.output_page(cx),
        }
    }

    pub(super) fn output_deadline(&self, now: Instant) -> Option<Instant> {
        self.output.get(&())?.scroll.animation_end(now)
    }

    fn output_page(&self, cx: &Cx<Self>) -> usize {
        let views = cx.views();
        let page = with_measuring_pen(views.style(), views.fonts(), |painter| {
            let (layout, _) = self.output.get(&())?.layout(painter, &views)?;

            Some(layout.page)
        });

        page.unwrap_or(1)
    }

    fn press_output_button(&mut self, button: usize, cx: &mut Cx<Self>) {
        let Some(output) = self.output.remove(&(), cx) else {
            return;
        };
        if let Some(action) = output.state.actions.get(button) {
            cx.send((action.make_msg)());
        }
    }

    fn output_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let page = self.output_page(cx) as f64;
        let Some(output) = self.output.get(&()) else {
            return;
        };
        let (count, focus) = (output.state.actions.len(), output.focus);
        match action {
            KeyAction::CommonCancel => _ = self.output.remove(&(), cx),
            KeyAction::ListUp => self.scroll_output(-1.0, cx),
            KeyAction::ListDown => self.scroll_output(1.0, cx),
            KeyAction::ListPageUp => self.scroll_output(-page, cx),
            KeyAction::ListPageDown => self.scroll_output(page, cx),
            KeyAction::ListFirst => self.scroll_output(f64::MIN, cx),
            KeyAction::ListLast => self.scroll_output(f64::MAX, cx),
            KeyAction::FocusNext | KeyAction::FocusPrev if count > 0 => {
                let next = match (focus, action == KeyAction::FocusNext) {
                    (None, true) => 0,
                    (None, false) => count - 1,
                    (Some(focus), true) => (focus + 1) % count,
                    (Some(focus), false) => (focus + count - 1) % count,
                };
                if let Some(output) = self.output.get_mut(&(), cx) {
                    output.focus = Some(next);
                }
            }
            KeyAction::ListAccept => {
                if let Some(focus) = focus {
                    self.press_output_button(focus, cx);
                }
            }
            _ => {}
        }
    }

    fn output_wheel(&mut self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        let (rows, now) = (self.output_rows(cx), cx.now);
        let line = cx.style().line() as f64;
        if let Some(output) = self.output.get_mut(&(), cx) {
            output.scroll.wheel(wheel, line, rows, now);
        }
    }

    pub(super) fn output_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(action, _) => self.output_action(action, cx),
            Input::Close => _ = self.output.remove(&(), cx),
            Input::Wheel { delta, phase, .. } => self.output_wheel((delta, phase), cx),
            Input::Pointer {
                button: Button::Left,
                spot: HitSpot::GitOutput(spot),
                ..
            } => match spot {
                OutputSpot::Close => _ = self.output.remove(&(), cx),
                OutputSpot::Button(button) => self.press_output_button(button, cx),
                OutputSpot::Lines => {}
            },
            _ => {}
        }
    }

    pub(super) fn output_hit_test(&self, at: Point, views: &ViewReader) -> Option<HitInfo> {
        let output = self.output.get(&())?;
        let rect = views.place(&OUTPUT_AREA)?.1.rect;
        let at = (at.x - rect.x, at.y - rect.y);
        let spot = with_measuring_pen(views.style(), views.fonts(), |painter| {
            output.layout(painter, views)?.0.under(painter, at)
        });

        Some(match spot {
            Some(spot) => HitInfo {
                spot: HitSpot::GitOutput(spot),
                cursor_icon: match spot {
                    OutputSpot::Lines => CursorIcon::Default,
                    _ => CursorIcon::Pointer,
                },
                ..HitInfo::default()
            },
            None => HitInfo::default(),
        })
    }

    pub(super) fn output_paint(
        &self,
        rect: Rect,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let hovered = match views.hovered_spot(&OUTPUT_AREA) {
            Some(HitSpot::GitOutput(spot)) => Some(spot),
            _ => None,
        };
        let fonts = views.fonts();
        let painter = &mut Painter { out, style, fonts };
        let Some(output) = self.output.get(&()) else {
            return;
        };
        if let Some((layout, _)) = output.layout(painter, views) {
            output.with(Some(now), |window| {
                layout.paint(painter, window, rect.area(), hovered)
            });
        }
    }
}
