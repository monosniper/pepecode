//! Захват указателя нажатой областью и перетаскивание.

use std::time::Instant;

use super::{AUTOSCROLL_INTERVAL, AUTOSCROLL_MAX_STEP, CapturedPointer, DRAG_THRESHOLD};
use crate::exec::{
    Exec,
    component::{ComponentId, Step},
    input::{Input, PointerCapture},
    view::Point,
};

impl Exec {
    /// Захватывает указатель до отпускания, если нажата область компонента `component`.
    pub(in crate::exec) fn capture_pointer(
        &mut self,
        component: ComponentId,
        capture: PointerCapture,
    ) {
        let pressed = self
            .pointer
            .pressed
            .take_if(|(area, ..)| area.component == component);
        if let Some((area, spot, press_point)) = pressed {
            self.pointer.captured = Some(CapturedPointer {
                area,
                spot,
                capture,
                press_point,
                is_dragged: false,
                last_autoscroll: None,
            });
        }
    }

    /// Захваченный указатель сдвинули в точку `at`.
    pub(super) fn drag(&mut self, at: Point) {
        let threshold = DRAG_THRESHOLD
            * self
                .read::<crate::exec::view::Window>(&())
                .map_or(1.0, |window| window.scale);
        let Some(captured) = &mut self.pointer.captured else {
            return;
        };
        let distance = (at.x - captured.press_point.x).hypot(at.y - captured.press_point.y);
        captured.is_dragged |= captured.capture != PointerCapture::DragItem || distance > threshold;
        if captured.is_dragged {
            self.drag_step(at, None);
        }
    }

    /// Отправляет шаг перетаскивания в точку `at`. `previous_step` есть, только если это
    /// автопрокрутка: когда был прошлый её шаг.
    pub(super) fn drag_step(&mut self, at: Point, previous_step: Option<Instant>) {
        let Some(area) = self.pointer.captured.as_ref().map(|it| it.area.clone()) else {
            return;
        };
        let is_beyond_edge = matches!(self.hit_test(&area, at), Ok(Some(hit)) if hit.autoscrolls);
        // Если владелец запаниковал, захвата уже нет.
        let now = self.now;
        let Some(captured) = &mut self.pointer.captured else {
            return;
        };
        let spot = captured.spot;
        let autoscroll_seconds = previous_step
            .map(|previous_step| (now - previous_step).min(AUTOSCROLL_MAX_STEP).as_secs_f64());
        captured.last_autoscroll = match previous_step {
            Some(_) => is_beyond_edge.then_some(now),
            None => is_beyond_edge.then(|| captured.last_autoscroll.unwrap_or(now)),
        };
        if previous_step.is_none() || is_beyond_edge {
            self.push(Step::Input(
                area,
                Input::Drag {
                    at,
                    spot,
                    autoscroll_seconds,
                },
            ));
        }
    }

    /// Делает шаг автопрокрутки, если указатель стоит за краем и время шага пришло.
    pub(in crate::exec) fn autoscroll_step(&mut self) {
        let previous_step = self
            .pointer
            .captured
            .as_ref()
            .and_then(|it| it.last_autoscroll);
        if let Some((previous_step, at)) = previous_step.zip(self.pointer.position)
            && previous_step + AUTOSCROLL_INTERVAL <= self.now
        {
            self.drag_step(at, Some(previous_step));
            self.run();
        }
    }

    /// Кончает захват в точке `at`. Если шла автопрокрутка, область получает ещё один шаг
    /// перетаскивания - туда, где указатель отпустили.
    pub(super) fn finish_drag(&mut self, at: Point) {
        self.pointer.pressed = None;
        let Some(captured) = self.pointer.captured.take() else {
            return;
        };
        let CapturedPointer {
            area,
            spot,
            is_dragged,
            last_autoscroll,
            ..
        } = captured;
        self.push(Step::Input(
            area.clone(),
            Input::Release {
                at,
                spot,
                is_dragged,
            },
        ));
        if last_autoscroll.is_some() && self.is_on_screen(&area) {
            let autoscroll_seconds = None;
            self.push(Step::Input(
                area,
                Input::Drag {
                    at,
                    spot,
                    autoscroll_seconds,
                },
            ));
        }
    }

    /// Кончает захват в последней точке указателя, не дожидаясь отпускания.
    pub(super) fn finish_drag_in_place(&mut self) {
        if let Some(at) = self.pointer.position {
            self.finish_drag(at);
        }
    }

    /// Указатель пропал: перетаскивание предмета отменяется, остальные кончаются в последней его
    /// точке.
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
