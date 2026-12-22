//! Прокрутка: колесо, плавная прокрутка, инерция, предел, показ места, полоса. Место - у
//! владельца: верх текста в рядах, верх списка в строках или пикселях. Действие отдаёт, на
//! сколько его сдвинуть.

use std::time::{Duration, Instant};

use pepe_lib::editor::{
    caret_tracking::{follow_caret, reveal},
    jump::landing_top,
    scroll::{
        BAR_FADE, BAR_VISIBLE_TIME, INERTIA_DECAY, NOTCH_DECAY, SCROLL_END_THRESHOLD,
        VELOCITY_DECAY, WheelInput, bar_alpha, fade,
    },
};

/// Место и наибольшее место.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollRange {
    pub position: f64,
    pub max: f64,
}

/// Плавная прокрутка: убывающая добавка к месту.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoveAnimation {
    /// Путь от начала плавной прокрутки.
    path: f64,
    /// Его часть за пределом: до предела плавная прокрутка идёт, будто предела нет.
    overshoot: f64,
    /// Время, за которое остаток пути сокращается в e раз, в секундах.
    decay: f64,
    start: Instant,
    end: Instant,
}

impl MoveAnimation {
    /// Остаток пути `path` гаснет за `decay`; место дальше предела на `over`.
    fn new(path: f64, over: f64, decay: f64, start: Instant) -> Option<MoveAnimation> {
        Self::with_threshold(
            over.abs().max(SCROLL_END_THRESHOLD),
            (path, over),
            decay,
            start,
        )
    }

    /// То же без предела: кончается, когда остаток не больше `rest`.
    pub fn without_limit(
        path: f64,
        rest: f64,
        decay: f64,
        start: Instant,
    ) -> Option<MoveAnimation> {
        Self::with_threshold(rest, (path, 0.0), decay, start)
    }

    fn with_threshold(
        rest: f64,
        (path, over): (f64, f64),
        decay: f64,
        start: Instant,
    ) -> Option<MoveAnimation> {
        if path.abs() <= rest {
            return None;
        }
        let span = decay * (path.abs() / rest).ln();

        Some(MoveAnimation {
            path,
            overshoot: over,
            decay,
            start,
            end: start + Duration::from_secs_f64(span),
        })
    }

    pub fn end(&self) -> Instant {
        self.end
    }

    /// Остаток пути в `now`, вместе с частью за пределом.
    fn remaining(&self, now: Instant) -> f64 {
        if now >= self.end {
            return 0.0;
        }

        self.path * fade(now.saturating_duration_since(self.start), self.decay)
    }

    /// Добавка в `now`; после конца - ноль.
    pub fn offset(&self, now: Instant) -> f64 {
        if now >= self.end {
            return 0.0;
        }

        self.overshoot - self.remaining(now)
    }

    /// Та же плавная прокрутка у места, которое движется навстречу и меряется единицами в `unit`
    /// раз мельче.
    pub fn reversed_in_units(self, unit: f64) -> MoveAnimation {
        MoveAnimation {
            path: -self.path * unit,
            overshoot: -self.overshoot * unit,
            ..self
        }
    }
}

/// Целые шаги по `unit` в накопленном `path`; остаток остаётся.
pub(super) fn take_whole_steps(path: &mut f64, unit: f64) -> isize {
    let steps = (*path / unit).trunc();
    *path -= steps * unit;

    steps as isize
}

/// Прокрутка целыми рядами, без плавной прокрутки.
#[derive(Debug, Default)]
pub struct RowScroll {
    /// Путь пальцев, ещё не набравший на ряд.
    path: f64,
}

impl RowScroll {
    /// На сколько рядов сдвинуть: щелчок - ряд, пальцы копят, оторванные забывают.
    pub fn wheel(&mut self, wheel: WheelInput) -> isize {
        match wheel {
            WheelInput::Notch(0.0) => 0,
            WheelInput::Notch(lines) => lines.signum() as isize,
            WheelInput::Fingers(lines) => {
                self.path += lines;

                take_whole_steps(&mut self.path, 1.0)
            }
            WheelInput::FingersLifted => {
                self.path = 0.0;

                0
            }
        }
    }
}

/// Остаток прерванной плавной прокрутки.
#[derive(Clone, Copy, Debug)]
pub struct PausedAnimation {
    path: f64,
    decay: f64,
}

/// Полоса прокрутки: высота области и ряда в точках, масштаб, рядов всего.
#[derive(Clone, Copy, Debug)]
pub struct ScrollbarGeometry {
    pub height: usize,
    pub line: usize,
    pub scale: f32,
    pub rows: usize,
}

impl ScrollbarGeometry {
    /// Верх и длина ползунка при нарисованном верхе `top`; прокручивать нечего - его нет.
    pub fn thumb(&self, top: f64) -> Option<(f64, f64)> {
        pepe_ui::draw::scrollbar::thumb_at(self.height, self.scale, self.line, (top, self.rows))
    }
}

#[derive(Debug, Default)]
pub struct Scroll {
    animation: Option<MoveAnimation>,
    /// Недавний путь пальцев с затуханием `VELOCITY_DECAY` и когда он посчитан.
    impulse: Option<(f64, Instant)>,
    /// Когда прокручивали; пока движется - конец плавной прокрутки.
    last_scroll: Option<Instant>,
    /// Когда прокручивали до нынешней плавной прокрутки: прерванная до первого шага, она полосы не
    /// показывает.
    previous_scroll: Option<Instant>,
    /// Где внутри ползунка его держат.
    thumb_grab_offset: Option<f64>,
    /// Указатель стоит на полосе.
    hovered: bool,
}

impl Scroll {
    pub fn animation(&self) -> Option<MoveAnimation> {
        self.animation
    }

    /// Место `at`, нарисованное в `now`.
    pub fn drawn(&self, at: f64, now: Instant) -> f64 {
        at + self.animation.map_or(0.0, |glide| glide.offset(now))
    }

    pub fn is_moving(&self, now: Instant) -> bool {
        self.animation.is_some_and(|glide| now < glide.end)
    }

    /// Щелчки копятся в плавной прокрутке, пальцы двигают сразу, оторванные дают инерцию.
    pub fn wheel(&mut self, wheel: WheelInput, span: ScrollRange, now: Instant) -> f64 {
        let drawn = self.drawn(span.position, now);
        match wheel {
            WheelInput::Notch(path) => {
                self.impulse = None;
                let pushed = self.animation.filter(|glide| glide.decay == NOTCH_DECAY);
                let rest = pushed.map_or(0.0, |glide| glide.remaining(now));

                self.start(drawn, rest + path, NOTCH_DECAY, span, now)
            }
            WheelInput::Fingers(path) => {
                self.impulse = Some((self.impulse(now) + path, now));

                self.scroll_by(path, span, now)
            }
            WheelInput::FingersLifted => {
                let path = self.impulse(now) / VELOCITY_DECAY * INERTIA_DECAY;
                self.impulse = None;
                if path.abs() < SCROLL_END_THRESHOLD {
                    return 0.0;
                }

                self.start(drawn, path, INERTIA_DECAY, span, now)
            }
        }
    }

    /// Сдвиг на `path` сразу: плавная прокрутка прервана.
    pub fn scroll_by(&mut self, path: f64, span: ScrollRange, now: Instant) -> f64 {
        let drawn = self.drawn(span.position, now);
        let to = clamp_to_range(drawn + path, drawn, span.max);
        self.cancel_animation(now);
        if to != drawn {
            self.last_scroll = Some(now);
        }

        to - span.position
    }

    /// Плавная прокрутка на `lines` строк, после которой строка `row` видна среди `page`.
    pub fn page(
        &mut self,
        (row, page): (f64, f64),
        lines: f64,
        span: ScrollRange,
        now: Instant,
    ) -> f64 {
        let drawn = self.drawn(span.position, now);
        let path = follow_caret(row, drawn, span.max, page, lines);

        self.start(drawn, path, NOTCH_DECAY, span, now)
    }

    /// Отрезок от `from` до `to` виден в окне размером `view`, длиннее окна - с начала; плавная
    /// прокрутка прервана.
    pub fn scroll_into_view(
        &mut self,
        (from, to): (f64, f64),
        view: f64,
        at: f64,
        now: Instant,
    ) -> f64 {
        let stopped = self.stop(at, now);
        let shift = reveal(from, to, at + stopped, view);
        if shift != 0.0 {
            self.last_scroll = Some(now);
        }

        stopped + shift
    }

    /// Переход к ряду `row` в окне из `page` рядов: ряд виден, с `center` - в середине; плавная
    /// прокрутка прервана.
    pub fn scroll_to_row(
        &mut self,
        (row, center): (usize, bool),
        page: f64,
        ScrollRange {
            position: at,
            max: last,
        }: ScrollRange,
        now: Instant,
    ) -> f64 {
        let stopped = at + self.stop(at, now);
        let views = stopped + follow_caret(row as f64, stopped, last, page, 0.0);
        let top =
            landing_top(row, last as usize + 1, page as usize, views, center).unwrap_or(views);
        if top != stopped {
            self.last_scroll = Some(now);
        }

        top - at
    }

    /// Плавная прокрутка прервана на нарисованном, скорость пальцев забыта.
    pub fn stop(&mut self, at: f64, now: Instant) -> f64 {
        let shift = self.drawn(at, now) - at;
        self.cancel_animation(now);
        self.impulse = None;

        shift
    }

    /// Место сейчас сменится мимо прокрутки: плавная прокрутка стоит на нарисованном до `resume`.
    pub fn pause(&mut self, at: f64, now: Instant) -> (f64, Option<PausedAnimation>) {
        let shift = self.drawn(at, now) - at;
        let moving = self.animation.filter(|glide| now < glide.end);
        let paused = moving.map(|glide| PausedAnimation {
            path: glide.remaining(now),
            decay: glide.decay,
        });
        self.cancel_animation(now);

        (shift, paused)
    }

    pub fn resume(
        &mut self,
        paused: Option<PausedAnimation>,
        span: ScrollRange,
        now: Instant,
    ) -> f64 {
        paused.map_or(0.0, |it| {
            self.start(span.position, it.path, it.decay, span, now)
        })
    }

    /// Прокручиваемое скрыто: всё стоит, полосы нет.
    pub fn hide(&mut self, at: f64, now: Instant) -> f64 {
        let shift = self.stop(at, now);
        *self = Scroll::default();

        shift
    }

    /// Ползунок тянут на высоте `y` области: взят в месте нажатия, мимо ползунка - серединой.
    pub fn drag_bar(&mut self, y: f64, bar: ScrollbarGeometry, at: f64, now: Instant) -> f64 {
        let drawn = self.drawn(at, now);
        let Some(thumb) = bar.thumb(drawn) else {
            return 0.0;
        };
        let grab_offset = *self.thumb_grab_offset.get_or_insert_with(|| {
            let (top, length) = thumb;
            let inside = Some(y - top).filter(|grab_offset| (0.0..length).contains(grab_offset));

            inside.unwrap_or(length / 2.0)
        });
        let stopped = self.stop(at, now);
        self.last_scroll = Some(now);

        stopped + pepe_ui::draw::scrollbar::thumb_path(y - grab_offset, bar.height, thumb, bar.rows)
    }

    pub fn release_bar(&mut self) {
        self.thumb_grab_offset = None;
    }

    /// Указатель встал на полосу или сошёл с неё: исчезает она с этого времени.
    pub fn hover_bar(&mut self, hovered: bool, now: Instant) {
        (self.hovered, self.last_scroll) = (hovered, Some(now));
    }

    /// Видна ли полоса и без прокрутки: под указателем или её держат.
    fn is_bar_in_use(&self) -> bool {
        self.hovered || self.thumb_grab_offset.is_some()
    }

    /// Видимость полосы от 0 до 255.
    pub fn scrollbar_alpha(&self, now: Instant) -> u32 {
        let idle = self.last_scroll.map(|at| now.saturating_duration_since(at));

        bar_alpha(self.is_bar_in_use(), idle)
    }

    /// Когда рисовать дальше; `true` - до этого времени нужен каждый кадр.
    pub fn next_redraw(&self, now: Instant) -> Option<(Instant, bool)> {
        if let Some(glide) = self.animation.filter(|glide| now < glide.end) {
            return Some((glide.end, true));
        }
        let fades = self.last_scroll.filter(|_| !self.is_bar_in_use())? + BAR_VISIBLE_TIME;
        let gone = fades + BAR_FADE;

        match now {
            _ if now < fades => Some((fades, false)),
            _ if now < gone => Some((gone, true)),
            _ => None,
        }
    }

    /// Плавная прокрутка на `path` от нарисованного места `drawn`; место сразу конечное.
    fn start(&mut self, drawn: f64, path: f64, decay: f64, span: ScrollRange, now: Instant) -> f64 {
        let goal = drawn + path;
        let to = clamp_to_range(goal, drawn, span.max);
        self.cancel_animation(now);
        self.animation = MoveAnimation::new(path, goal - to, decay, now);
        if to != drawn {
            self.previous_scroll = self.last_scroll;
            self.last_scroll = Some(self.animation.map_or(now, |glide| glide.end));
        }

        to - span.position
    }

    /// Плавной прокрутки нет; шла - прокручивали до `now`, а не успела тронуться - прокрутки не
    /// было.
    fn cancel_animation(&mut self, now: Instant) {
        if let Some(glide) = self.animation.filter(|glide| now < glide.end) {
            self.last_scroll = match now > glide.start {
                true => Some(now),
                false => self.previous_scroll,
            };
        }
        self.animation = None;
    }

    fn impulse(&self, now: Instant) -> f64 {
        self.impulse.map_or(0.0, |(path, at)| {
            path * fade(now.saturating_duration_since(at), VELOCITY_DECAY)
        })
    }
}

/// `to` не дальше `0..=last`; `from` за пределом назад не дёргается.
fn clamp_to_range(to: f64, from: f64, last: f64) -> f64 {
    to.clamp(0.0, last.max(from).max(0.0))
}

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "часы тестов")]
mod tests {
    use super::*;

    const BAR: ScrollbarGeometry = ScrollbarGeometry {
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
        let mut span = ScrollRange {
            position: 0.0,
            max: 20.0,
        };
        span.position += scroll.wheel(WheelInput::Notch(3.0).times(20.0), span, now);
        assert_eq!(span.position, 20.0);
        assert_eq!(scroll.drawn(span.position, now), 0.0);
        assert_eq!(scroll.drawn(span.position, after(now, 5000)), 20.0);
        let later = after(now, 5000);
        span.position += scroll.scroll_into_view((0.0, 10.0), 40.0, span.position, later);
        assert_eq!(span.position, 0.0);
        span.position += scroll.scroll_into_view((40.0, 60.0), 40.0, span.position, later);
        assert_eq!(span.position, 20.0);
        // Отрезок длиннее окна виден с начала.
        span.position += scroll.scroll_into_view((5.0, 100.0), 40.0, span.position, later);
        assert_eq!(span.position, 5.0);
    }

    #[test]
    fn whole_rows_are_gathered_from_the_fingers() {
        let mut rows = RowScroll::default();
        assert_eq!(rows.wheel(WheelInput::Notch(3.0)), 1, "щелчок - ряд");
        assert_eq!(rows.wheel(WheelInput::Notch(-9.0)), -1);
        assert_eq!(rows.wheel(WheelInput::Notch(0.0)), 0, "вбок");
        assert_eq!(rows.wheel(WheelInput::Fingers(0.7)), 0);
        assert_eq!(rows.wheel(WheelInput::Fingers(1.5)), 2, "остаток - в счёт");
        assert_eq!(rows.wheel(WheelInput::FingersLifted), 0);
        assert_eq!(rows.wheel(WheelInput::Fingers(0.9)), 0, "оторванные забыты");
    }

    #[test]
    fn place_beyond_the_limit_is_not_pulled_back() {
        let (now, mut scroll) = (Instant::now(), Scroll::default());
        let span = ScrollRange {
            position: 120.0,
            max: 100.0,
        };
        assert_eq!(scroll.wheel(WheelInput::Fingers(5.0), span, now), 0.0);
        assert_eq!(scroll.wheel(WheelInput::Notch(5.0), span, now), 0.0);
        assert!(!scroll.is_moving(now));
        assert_eq!(scroll.wheel(WheelInput::Fingers(-5.0), span, now), -5.0);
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
        assert_eq!(scroll.scrollbar_alpha(after(now, 5000)), 255);
        assert_eq!(scroll.next_redraw(now), None);
        scroll.release_bar();
        assert_eq!(scroll.scrollbar_alpha(now + BAR_VISIBLE_TIME), 255);
        assert_eq!(
            scroll.scrollbar_alpha(now + BAR_VISIBLE_TIME + BAR_FADE / 2),
            127
        );
        assert_eq!(scroll.scrollbar_alpha(now + BAR_VISIBLE_TIME + BAR_FADE), 0);
        // Под указателем видна, сошёл - исчезает с этого времени.
        scroll.hover_bar(true, after(now, 4000));
        assert_eq!(scroll.scrollbar_alpha(after(now, 9000)), 255);
        assert_eq!(scroll.next_redraw(after(now, 4000)), None);
        scroll.hover_bar(false, after(now, 9000));
        assert_eq!(
            scroll.scrollbar_alpha(after(now, 9000) + BAR_VISIBLE_TIME + BAR_FADE / 2),
            127
        );

        // Мимо ползунка - берётся серединой; плавная прокрутка стоит.
        at += scroll.wheel(
            WheelInput::Notch(-30.0),
            ScrollRange {
                position: at,
                max: 100.0,
            },
            now,
        );
        at += scroll.drag_bar(200.0, BAR, at, after(now, 16));
        assert!(!scroll.is_moving(after(now, 16)));
        near(BAR.thumb(at).unwrap().0, 200.0 - length / 2.0);
    }

    #[test]
    fn short_text_has_no_bar_to_drag() {
        let (now, mut scroll) = (Instant::now(), Scroll::default());
        let bar = ScrollbarGeometry { rows: 1, ..BAR };
        assert_eq!(bar.thumb(0.0), None);
        assert_eq!(scroll.drag_bar(50.0, bar, 0.0, now), 0.0);
        assert_eq!(scroll.scrollbar_alpha(now), 0);
    }
}
