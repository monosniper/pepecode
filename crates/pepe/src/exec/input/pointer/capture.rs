//! Захват указателя нажатой областью и перетаскивание.

use std::time::Instant;

use super::{AUTOSCROLL_INTERVAL, AUTOSCROLL_MAX_STEP, CapturedPointer, DRAG_THRESHOLD};
use crate::exec::{
    Exec,
    component::{ComponentId, Step},
    input::{Input, PointerCapture},
    view::Point,
};

/// Захват и перетаскивание.
impl Exec {
    /// Нажатая область компонента `component` захватывает указатель до отпускания.
    pub(in crate::exec) fn capture_pointer(
        &mut self,
        component: ComponentId,
        grab: PointerCapture,
    ) {
        let pressed = self
            .pointer
            .pressed
            .take_if(|(area, ..)| area.component == component);
        if let Some((area, spot, from)) = pressed {
            self.pointer.captured = Some(CapturedPointer {
                area,
                spot,
                capture: grab,
                press_point: from,
                moved: false,
                last_autoscroll: None,
            });
        }
    }

    /// Захваченный указатель тянут в точку `at`.
    pub(super) fn drag(&mut self, at: Point) {
        let far = DRAG_THRESHOLD
            * self
                .read::<crate::exec::view::Window>(&())
                .map_or(1.0, |it| it.scale);
        let Some(held) = &mut self.pointer.captured else {
            return;
        };
        let path = (at.x - held.press_point.x).hypot(at.y - held.press_point.y);
        held.moved |= held.capture != PointerCapture::DragItem || path > far;
        if held.moved {
            self.drag_step(at, None);
        }
    }

    /// Шаг перетаскивания в точку `at`; `since` - прошлый шаг автопрокрутки, если указатель стоит.
    pub(super) fn drag_step(&mut self, at: Point, since: Option<Instant>) {
        let Some(area) = self.pointer.captured.as_ref().map(|it| it.area.clone()) else {
            return;
        };
        let beyond = matches!(self.hit_test(&area, at), Ok(Some(under)) if under.autoscrolls);
        // Владелец мог запаниковать: захвата нет.
        let now = self.now;
        let Some(held) = &mut self.pointer.captured else {
            return;
        };
        let spot = held.spot;
        let pull = since.map(|since| (now - since).min(AUTOSCROLL_MAX_STEP).as_secs_f64());
        held.last_autoscroll = match since {
            Some(_) => beyond.then_some(now),
            None => beyond.then(|| held.last_autoscroll.unwrap_or(now)),
        };
        if since.is_none() || beyond {
            self.push(Step::Input(
                area,
                Input::Drag {
                    at,
                    spot,
                    autoscroll_seconds: pull,
                },
            ));
        }
    }

    /// Автопрокрутка: указатель стоит за краем, перетаскивание идёт к нему по времени.
    pub(in crate::exec) fn autoscroll_step(&mut self) {
        let since = self
            .pointer
            .captured
            .as_ref()
            .and_then(|it| it.last_autoscroll);
        if let Some((since, at)) = since.zip(self.pointer.position)
            && since + AUTOSCROLL_INTERVAL <= self.now
        {
            self.drag_step(at, Some(since));
            self.run();
        }
    }

    /// Захват кончен в точке `at`: после шагов автопрокрутки - ещё шаг туда, где отпустили.
    pub(super) fn finish_drag(&mut self, at: Point) {
        self.pointer.pressed = None;
        let Some(held) = self.pointer.captured.take() else {
            return;
        };
        let CapturedPointer {
            area,
            spot,
            moved,
            last_autoscroll: beyond,
            ..
        } = held;
        self.push(Step::Input(
            area.clone(),
            Input::Release { at, spot, moved },
        ));
        if beyond.is_some() && self.is_on_screen(&area) {
            let pull = None;
            self.push(Step::Input(
                area,
                Input::Drag {
                    at,
                    spot,
                    autoscroll_seconds: pull,
                },
            ));
        }
    }

    /// Отпускания не было и не будет: захват кончен там, где указатель был последним.
    pub(super) fn finish_drag_in_place(&mut self) {
        if let Some(at) = self.pointer.position {
            self.finish_drag(at);
        }
    }

    /// Указатель отняли: перетаскиваемое возвращается, прочее кончено там, где указатель был.
    pub(super) fn handle_pointer_lost(&mut self) {
        match self.pointer.is_dragging_item() {
            true => self.cancel_drag(),
            false => self.finish_drag_in_place(),
        }
    }

    pub(in crate::exec::input) fn cancel_drag(&mut self) {
        self.pointer.pressed = None;
        if let Some(CapturedPointer { area, spot, .. }) = self.pointer.captured.take() {
            self.push(Step::Input(area, Input::Cancel(spot)));
        }
    }
}
