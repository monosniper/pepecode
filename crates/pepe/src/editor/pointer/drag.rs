//! Протяжка выделения и автопрокрутка у краёв текста.

use std::time::Instant;

use pepe_core::Command;

use crate::paint;
use crate::{
    app::App,
    editor::layout::{pane, scale, text_height},
};

/// Наибольший учитываемый интервал между кадрами автопрокрутки, в секундах.
const DRAG_STEP: f64 = 0.05;

impl App {
    /// Протяжка: выделение тянется до указателя; указатель за краем текста считается стоящим
    /// на крайней целой строке. Область просмотра не двигается, это дело `drag_scroll`.
    pub(crate) fn drag(&mut self) {
        let (Some(surface), true) = (&self.surface, self.mouse.dragging) else {
            return;
        };
        let y = self
            .mouse
            .at
            .y
            .clamp(0.0, text_height(surface.window(), self.split) - 1.0);
        if let (Some(cursor), Some(editor)) =
            (self.pointed(y), self.tabs.list.get_mut(self.tabs.active))
        {
            let select = true;
            if editor.apply(Command::Place { cursor, select }) {
                self.blink_start = Instant::now();
                surface.window().request_redraw();
            }
        }
    }

    /// Скорость автопрокрутки вниз, в строках в секунду, и вправо, в символах в секунду: не ноль,
    /// пока при протяжке указатель стоит за краем текста. Правым краем служит полоса прокрутки:
    /// в окне во весь экран указателю некуда уйти правее.
    pub(crate) fn drag_speed(&mut self) -> (f64, f64) {
        let (Some(surface), Some(editor), true) = (
            &self.surface,
            self.tabs.list.get(self.tabs.active),
            self.mouse.dragging,
        ) else {
            return (0.0, 0.0);
        };
        let window = surface.window();
        let scale = scale(window, self.split);
        let (width, at) = (pane(window, self.split).width, self.mouse.at);
        let cell = f64::from(self.painter.cell_width(scale));
        let numbers = width as f64 - self.painter.text_columns(width, scale, editor) * cell;
        let line_height = paint::line_height(scale) as f64;

        (
            drag_speed(at.y, 0.0, text_height(window, self.split), line_height),
            drag_speed(at.x, numbers, paint::bar_left(width, scale) as f64, cell),
        )
    }

    /// Шаг автопрокрутки: область просмотра едет в сторону указателя.
    /// Возвращает, нужен ли следующий кадр.
    pub(crate) fn drag_scroll(&mut self, now: Instant) -> bool {
        let (down, right) = self.drag_speed();
        let (Some(editor), true) = (
            self.tabs.list.get_mut(self.tabs.active),
            (down, right) != (0.0, 0.0),
        ) else {
            self.mouse.dragged = None;

            return false;
        };
        // Первый шаг только запоминает время: путь считается от него.
        let Some(before) = self.mouse.dragged.replace(now) else {
            return true;
        };
        let elapsed = (now - before).as_secs_f64().min(DRAG_STEP);
        let scrolled = editor.apply(Command::Scroll(down * elapsed));

        self.slide(self.tabs.active, right * elapsed) | scrolled
    }
}

/// Скорость автопрокрутки в строках или символах в секунду для указателя в точке `at` оси, вдоль
/// которой текст занимает отрезок от `from` до `to`, при строке или символе размером `unit`:
/// ноль внутри текста, за краем растёт с расстоянием до него.
pub(crate) fn drag_speed(at: f64, from: f64, to: f64, unit: f64) -> f64 {
    let over = if at < from {
        at - from
    } else {
        (at - to).max(0.0)
    };
    if over == 0.0 {
        return 0.0;
    }

    (10.0 + over.abs() / unit * 15.0).min(300.0).copysign(over)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_speed_grows_with_the_distance_beyond_the_text() {
        let speed = |y| drag_speed(y, 0.0, 660.0, 22.0);

        assert_eq!(speed(0.0), 0.0);
        assert_eq!(speed(659.0), 0.0);
        assert_eq!(speed(660.0), 0.0);
        assert_eq!(speed(682.0), 25.0);
        assert_eq!(speed(-22.0), -25.0);
        assert_eq!(speed(-44.0), -40.0);
        assert_eq!(speed(1e6), 300.0);
        // Вбок: текст от номеров строк (60) до полосы прокрутки (700), символ 8 пикселей.
        assert_eq!(drag_speed(52.0, 60.0, 700.0, 8.0), -25.0);
        assert_eq!(drag_speed(60.0, 60.0, 700.0, 8.0), 0.0);
        assert_eq!(drag_speed(708.0, 60.0, 700.0, 8.0), 25.0);
    }
}
