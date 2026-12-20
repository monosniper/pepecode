//! Прокрутка: колесо, доезд, инерция, предел, показ места, полоса. Место - у владельца: верх
//! текста в рядах, верх списка в строках или пикселях. Действие отдаёт, на сколько его сдвинуть.

use std::time::{Duration, Instant};

use pepe_lib::editor::{
    commands::{follow_cursor, reveal},
    jump::landing_top,
    scroll::{
        BAR_FADE, BAR_HOLD, INERTIA_DECAY, PUSH_DECAY, REST_END, VELOCITY_DECAY, WheelInput,
        bar_alpha, fade,
    },
};

/// Место и наибольшее место.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub at: f64,
    pub last: f64,
}

/// Доезд: убывающая добавка к месту.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    /// Путь от начала доезда.
    path: f64,
    /// Его часть за пределом: до предела доезд идёт, будто предела нет.
    over: f64,
    /// Время, за которое остаток пути сокращается в e раз, в секундах.
    decay: f64,
    start: Instant,
    end: Instant,
}

impl Glide {
    /// Остаток пути `path` гаснет за `decay`; место дальше предела на `over`.
    fn new(path: f64, over: f64, decay: f64, start: Instant) -> Option<Glide> {
        Self::until(over.abs().max(REST_END), (path, over), decay, start)
    }

    /// То же без предела: кончается, когда остаток не больше `rest`.
    pub fn stopping(path: f64, rest: f64, decay: f64, start: Instant) -> Option<Glide> {
        Self::until(rest, (path, 0.0), decay, start)
    }

    fn until(rest: f64, (path, over): (f64, f64), decay: f64, start: Instant) -> Option<Glide> {
        if path.abs() <= rest {
            return None;
        }
        let span = decay * (path.abs() / rest).ln();

        Some(Glide {
            path,
            over,
            decay,
            start,
            end: start + Duration::from_secs_f64(span),
        })
    }

    pub fn end(&self) -> Instant {
        self.end
    }

    /// Остаток пути в `now`, вместе с частью за пределом.
    fn rest(&self, now: Instant) -> f64 {
        if now >= self.end {
            return 0.0;
        }

        self.path * fade(now.saturating_duration_since(self.start), self.decay)
    }

    /// Добавка в `now`; после конца - ноль.
    pub fn left(&self, now: Instant) -> f64 {
        if now >= self.end {
            return 0.0;
        }

        self.over - self.rest(now)
    }

    /// Тот же доезд у места, которое едет навстречу и меряется единицами в `unit` раз мельче.
    pub fn against(self, unit: f64) -> Glide {
        Glide {
            path: -self.path * unit,
            over: -self.over * unit,
            ..self
        }
    }
}

/// Целые шаги по `unit` в накопленном `path`; остаток остаётся.
pub(super) fn steps(path: &mut f64, unit: f64) -> isize {
    let steps = (*path / unit).trunc();
    *path -= steps * unit;

    steps as isize
}

/// Прокрутка целыми рядами, без доезда.
#[derive(Debug, Default)]
pub struct Whole {
    /// Путь пальцев, ещё не набравший на ряд.
    path: f64,
}

impl Whole {
    /// На сколько рядов сдвинуть: щелчок - ряд, пальцы копят, оторванные забывают.
    pub fn wheel(&mut self, wheel: WheelInput) -> isize {
        match wheel {
            WheelInput::Push(0.0) => 0,
            WheelInput::Push(lines) => lines.signum() as isize,
            WheelInput::Drag(lines) => {
                self.path += lines;

                steps(&mut self.path, 1.0)
            }
            WheelInput::Release => {
                self.path = 0.0;

                0
            }
        }
    }
}

/// Остаток прерванного доезда.
#[derive(Clone, Copy, Debug)]
pub struct Paused {
    path: f64,
    decay: f64,
}

/// Полоса прокрутки: высота области и ряда в точках, масштаб, рядов всего.
#[derive(Clone, Copy, Debug)]
pub struct Bar {
    pub height: usize,
    pub line: usize,
    pub scale: f32,
    pub rows: usize,
}

impl Bar {
    /// Верх и длина ползунка при нарисованном верхе `top`; прокручивать нечего - его нет.
    pub fn thumb(&self, top: f64) -> Option<(f64, f64)> {
        pepe_ui::draw::scrollbar::thumb_at(self.height, self.scale, self.line, (top, self.rows))
    }
}

#[derive(Debug, Default)]
pub struct Scroll {
    glide: Option<Glide>,
    /// Недавний путь пальцев с затуханием `VELOCITY_DECAY` и когда он посчитан.
    impulse: Option<(f64, Instant)>,
    /// Когда прокручивали; пока едет - конец доезда.
    moved: Option<Instant>,
    /// Когда прокручивали до нынешнего доезда: прерванный до первого шага, он полосы не
    /// показывает.
    before: Option<Instant>,
    /// Где внутри ползунка его держат.
    grip: Option<f64>,
    /// Указатель стоит на полосе.
    hovered: bool,
}

impl Scroll {
    pub fn glide(&self) -> Option<Glide> {
        self.glide
    }

    /// Место `at`, нарисованное в `now`.
    pub fn drawn(&self, at: f64, now: Instant) -> f64 {
        at + self.glide.map_or(0.0, |glide| glide.left(now))
    }

    pub fn moving(&self, now: Instant) -> bool {
        self.glide.is_some_and(|glide| now < glide.end)
    }

    /// Щелчки копятся в доезде, пальцы двигают сразу, оторванные дают инерцию.
    pub fn wheel(&mut self, wheel: WheelInput, span: Span, now: Instant) -> f64 {
        let drawn = self.drawn(span.at, now);
        match wheel {
            WheelInput::Push(path) => {
                self.impulse = None;
                let pushed = self.glide.filter(|glide| glide.decay == PUSH_DECAY);
                let rest = pushed.map_or(0.0, |glide| glide.rest(now));

                self.start(drawn, rest + path, PUSH_DECAY, span, now)
            }
            WheelInput::Drag(path) => {
                self.impulse = Some((self.impulse(now) + path, now));

                self.nudge(path, span, now)
            }
            WheelInput::Release => {
                let path = self.impulse(now) / VELOCITY_DECAY * INERTIA_DECAY;
                self.impulse = None;
                if path.abs() < REST_END {
                    return 0.0;
                }

                self.start(drawn, path, INERTIA_DECAY, span, now)
            }
        }
    }

    /// Сдвиг на `path` сразу: доезд прерван.
    pub fn nudge(&mut self, path: f64, span: Span, now: Instant) -> f64 {
        let drawn = self.drawn(span.at, now);
        let to = within(drawn + path, drawn, span.last);
        self.halt(now);
        if to != drawn {
            self.moved = Some(now);
        }

        to - span.at
    }

    /// Доезд на `lines` строк, после которого строка `row` видна среди `page`.
    pub fn page(&mut self, (row, page): (f64, f64), lines: f64, span: Span, now: Instant) -> f64 {
        let drawn = self.drawn(span.at, now);
        let path = follow_cursor(row, drawn, span.last, page, lines);

        self.start(drawn, path, PUSH_DECAY, span, now)
    }

    /// Отрезок от `from` до `to` виден в окне размером `view`, длиннее окна - с начала; доезд
    /// прерван.
    pub fn show(&mut self, (from, to): (f64, f64), view: f64, at: f64, now: Instant) -> f64 {
        let stopped = self.stop(at, now);
        let shift = reveal(from, to, at + stopped, view);
        if shift != 0.0 {
            self.moved = Some(now);
        }

        stopped + shift
    }

    /// Переход к ряду `row` в окне из `page` рядов: ряд виден, с `center` - в середине; доезд
    /// прерван.
    pub fn land(
        &mut self,
        (row, center): (usize, bool),
        page: f64,
        Span { at, last }: Span,
        now: Instant,
    ) -> f64 {
        let stopped = at + self.stop(at, now);
        let seen = stopped + follow_cursor(row as f64, stopped, last, page, 0.0);
        let top = landing_top(row, last as usize + 1, page as usize, seen, center).unwrap_or(seen);
        if top != stopped {
            self.moved = Some(now);
        }

        top - at
    }

    /// Доезд прерван на нарисованном, скорость пальцев забыта.
    pub fn stop(&mut self, at: f64, now: Instant) -> f64 {
        let shift = self.drawn(at, now) - at;
        self.halt(now);
        self.impulse = None;

        shift
    }

    /// Место сейчас сменится мимо прокрутки: доезд стоит на нарисованном до `resume`.
    pub fn pause(&mut self, at: f64, now: Instant) -> (f64, Option<Paused>) {
        let shift = self.drawn(at, now) - at;
        let moving = self.glide.filter(|glide| now < glide.end);
        let paused = moving.map(|glide| Paused {
            path: glide.rest(now),
            decay: glide.decay,
        });
        self.halt(now);

        (shift, paused)
    }

    pub fn resume(&mut self, paused: Option<Paused>, span: Span, now: Instant) -> f64 {
        paused.map_or(0.0, |it| self.start(span.at, it.path, it.decay, span, now))
    }

    /// Прокручиваемое скрыто: всё стоит, полосы нет.
    pub fn hide(&mut self, at: f64, now: Instant) -> f64 {
        let shift = self.stop(at, now);
        *self = Scroll::default();

        shift
    }

    /// Ползунок ведут на высоте `y` области: взят в месте нажатия, мимо ползунка - серединой.
    pub fn drag_bar(&mut self, y: f64, bar: Bar, at: f64, now: Instant) -> f64 {
        let drawn = self.drawn(at, now);
        let Some(thumb) = bar.thumb(drawn) else {
            return 0.0;
        };
        let grip = *self.grip.get_or_insert_with(|| {
            let (top, length) = thumb;
            let inside = Some(y - top).filter(|grip| (0.0..length).contains(grip));

            inside.unwrap_or(length / 2.0)
        });
        let stopped = self.stop(at, now);
        self.moved = Some(now);

        stopped + pepe_ui::draw::scrollbar::thumb_path(y - grip, bar.height, thumb, bar.rows)
    }

    pub fn release_bar(&mut self) {
        self.grip = None;
    }

    /// Указатель встал на полосу или сошёл с неё: гаснет она с этого времени.
    pub fn hover_bar(&mut self, hovered: bool, now: Instant) {
        (self.hovered, self.moved) = (hovered, Some(now));
    }

    /// Видна ли полоса и без прокрутки: под указателем или её держат.
    fn lit(&self) -> bool {
        self.hovered || self.grip.is_some()
    }

    /// Видимость полосы от 0 до 255.
    pub fn bar(&self, now: Instant) -> u32 {
        let idle = self.moved.map(|at| now.saturating_duration_since(at));

        bar_alpha(self.lit(), idle)
    }

    /// Когда рисовать дальше; `true` - до этого времени нужен каждый кадр.
    pub fn due(&self, now: Instant) -> Option<(Instant, bool)> {
        if let Some(glide) = self.glide.filter(|glide| now < glide.end) {
            return Some((glide.end, true));
        }
        let fades = self.moved.filter(|_| !self.lit())? + BAR_HOLD;
        let gone = fades + BAR_FADE;

        match now {
            _ if now < fades => Some((fades, false)),
            _ if now < gone => Some((gone, true)),
            _ => None,
        }
    }

    /// Доезд на `path` от нарисованного места `drawn`; место сразу конечное.
    fn start(&mut self, drawn: f64, path: f64, decay: f64, span: Span, now: Instant) -> f64 {
        let goal = drawn + path;
        let to = within(goal, drawn, span.last);
        self.halt(now);
        self.glide = Glide::new(path, goal - to, decay, now);
        if to != drawn {
            self.before = self.moved;
            self.moved = Some(self.glide.map_or(now, |glide| glide.end));
        }

        to - span.at
    }

    /// Доезда нет; ехал - прокручивали до `now`, а не успел тронуться - прокрутки не было.
    fn halt(&mut self, now: Instant) {
        if let Some(glide) = self.glide.filter(|glide| now < glide.end) {
            self.moved = match now > glide.start {
                true => Some(now),
                false => self.before,
            };
        }
        self.glide = None;
    }

    fn impulse(&self, now: Instant) -> f64 {
        self.impulse.map_or(0.0, |(path, at)| {
            path * fade(now.saturating_duration_since(at), VELOCITY_DECAY)
        })
    }
}

/// `to` не дальше `0..=last`; `from` за пределом назад не дёргается.
fn within(to: f64, from: f64, last: f64) -> f64 {
    to.clamp(0.0, last.max(from).max(0.0))
}

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "часы тестов")]
mod tests {
    use super::*;

    const BAR: Bar = Bar {
        height: 400,
        line: 20,
        scale: 1.0,
        rows: 101,
    };

    fn after(now: Instant, ms: u64) -> Instant {
        now + Duration::from_millis(ms)
    }

    fn near(one: f64, other: f64) {
        assert!((one - other).abs() < 1e-6, "{one} {other}");
    }

    /// Список строк разной высоты: место и предел - в пикселях.
    #[test]
    fn place_in_pixels_rolls_and_is_shown_by_its_span() {
        let (now, mut scroll) = (Instant::now(), Scroll::default());
        let mut span = Span {
            at: 0.0,
            last: 20.0,
        };
        span.at += scroll.wheel(WheelInput::Push(3.0).times(20.0), span, now);
        assert_eq!(span.at, 20.0);
        assert_eq!(scroll.drawn(span.at, now), 0.0);
        assert_eq!(scroll.drawn(span.at, after(now, 5000)), 20.0);
        let later = after(now, 5000);
        span.at += scroll.show((0.0, 10.0), 40.0, span.at, later);
        assert_eq!(span.at, 0.0);
        span.at += scroll.show((40.0, 60.0), 40.0, span.at, later);
        assert_eq!(span.at, 20.0);
        // Отрезок длиннее окна виден с начала.
        span.at += scroll.show((5.0, 100.0), 40.0, span.at, later);
        assert_eq!(span.at, 5.0);
    }

    #[test]
    fn whole_rows_are_gathered_from_the_fingers() {
        let mut rows = Whole::default();
        assert_eq!(rows.wheel(WheelInput::Push(3.0)), 1, "щелчок - ряд");
        assert_eq!(rows.wheel(WheelInput::Push(-9.0)), -1);
        assert_eq!(rows.wheel(WheelInput::Push(0.0)), 0, "вбок");
        assert_eq!(rows.wheel(WheelInput::Drag(0.7)), 0);
        assert_eq!(rows.wheel(WheelInput::Drag(1.5)), 2, "остаток - в счёт");
        assert_eq!(rows.wheel(WheelInput::Release), 0);
        assert_eq!(rows.wheel(WheelInput::Drag(0.9)), 0, "оторванные забыты");
    }

    #[test]
    fn place_beyond_the_limit_is_not_pulled_back() {
        let (now, mut scroll) = (Instant::now(), Scroll::default());
        let span = Span {
            at: 120.0,
            last: 100.0,
        };
        assert_eq!(scroll.wheel(WheelInput::Drag(5.0), span, now), 0.0);
        assert_eq!(scroll.wheel(WheelInput::Push(5.0), span, now), 0.0);
        assert!(!scroll.moving(now));
        assert_eq!(scroll.wheel(WheelInput::Drag(-5.0), span, now), -5.0);
    }

    #[test]
    fn thumb_is_held_where_it_was_taken() {
        let (now, mut scroll) = (Instant::now(), Scroll::default());
        let (top, length) = BAR.thumb(0.0).unwrap();
        assert_eq!(top, 0.0);
        let mut at = scroll.drag_bar(10.0, BAR, 0.0, now);
        assert_eq!(at, 0.0, "взят - стоит");
        at += scroll.drag_bar(60.0, BAR, at, now);
        near(BAR.thumb(at).unwrap().0, 50.0);
        at += scroll.drag_bar(1e6, BAR, at, now);
        near(at, 100.0);
        // Держат - видна и кадров не ждёт.
        assert_eq!(scroll.bar(after(now, 5000)), 255);
        assert_eq!(scroll.due(now), None);
        scroll.release_bar();
        assert_eq!(scroll.bar(after(now, 1000)), 255);
        assert_eq!(scroll.bar(after(now, 1100)), 127);
        assert_eq!(scroll.bar(after(now, 1200)), 0);
        // Под указателем видна, сошёл - гаснет с этого времени.
        scroll.hover_bar(true, after(now, 4000));
        assert_eq!(scroll.bar(after(now, 9000)), 255);
        assert_eq!(scroll.due(after(now, 4000)), None);
        scroll.hover_bar(false, after(now, 9000));
        assert_eq!(scroll.bar(after(now, 10_100)), 127);

        // Мимо ползунка - берётся серединой; доезд стоит.
        at += scroll.wheel(WheelInput::Push(-30.0), Span { at, last: 100.0 }, now);
        at += scroll.drag_bar(200.0, BAR, at, after(now, 16));
        assert!(!scroll.moving(after(now, 16)));
        near(BAR.thumb(at).unwrap().0, 200.0 - length / 2.0);
    }

    #[test]
    fn short_text_has_no_bar_to_drag() {
        let (now, mut scroll) = (Instant::now(), Scroll::default());
        let bar = Bar { rows: 1, ..BAR };
        assert_eq!(bar.thumb(0.0), None);
        assert_eq!(scroll.drag_bar(50.0, bar, 0.0, now), 0.0);
        assert_eq!(scroll.bar(now), 0);
    }
}
