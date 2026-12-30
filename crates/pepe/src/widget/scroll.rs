//! Прокрутка: колесо, плавная прокрутка, инерция, пределы, показ строки и полоса. Само место хранит
//! владелец: верх текста в рядах, верх списка в строках или пикселях. Действия возвращают, на
//! сколько его сдвинуть.

use std::time::{Duration, Instant};

use pepe_lib::editor::{
    caret_tracking::{follow_caret, reveal},
    jump::landing_top,
    scroll::{
        BAR_FADE, BAR_VISIBLE_TIME, INERTIA_DECAY, NOTCH_DECAY, SCROLL_END_THRESHOLD,
        TOUCHPAD_SPEED, VELOCITY_DECAY, WHEEL_LINES, WheelInput, bar_alpha, fade, wheel_of,
    },
};
use pepe_ui::draw::parts::WindowBody;
use winit::event::{MouseScrollDelta, TouchPhase};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollRange {
    pub position: f64,
    pub max: f64,
}

/// Анимация прокрутки. Место меняется сразу, а к нарисованному прибавляется сдвиг, который убывает
/// до нуля.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoveAnimation {
    /// Расстояние от начала до конца анимации.
    distance: f64,
    /// Какая часть расстояния лежит за пределом: до предела анимация идёт так, будто его нет.
    overshoot: f64,
    /// За сколько секунд остаток расстояния сокращается в e раз.
    decay: f64,
    start: Instant,
    end: Instant,
}

impl MoveAnimation {
    /// Анимация на `distance`, которая затухает за `decay`; её конец дальше предела на `overshoot`.
    fn new(distance: f64, overshoot: f64, decay: f64, start: Instant) -> Option<MoveAnimation> {
        Self::with_threshold(
            overshoot.abs().max(SCROLL_END_THRESHOLD),
            (distance, overshoot),
            decay,
            start,
        )
    }

    /// То же без предела: кончается, когда остаток не больше `threshold`.
    pub fn without_limit(
        distance: f64,
        threshold: f64,
        decay: f64,
        start: Instant,
    ) -> Option<MoveAnimation> {
        Self::with_threshold(threshold, (distance, 0.0), decay, start)
    }

    fn with_threshold(
        threshold: f64,
        (distance, overshoot): (f64, f64),
        decay: f64,
        start: Instant,
    ) -> Option<MoveAnimation> {
        if distance.abs() <= threshold {
            return None;
        }
        let duration = decay * (distance.abs() / threshold).ln();

        Some(MoveAnimation {
            distance,
            overshoot,
            decay,
            start,
            end: start + Duration::from_secs_f64(duration),
        })
    }

    pub fn end(&self) -> Instant {
        self.end
    }

    /// Остаток расстояния в момент `now` вместе с частью за пределом.
    fn remaining_distance(&self, now: Instant) -> f64 {
        if now >= self.end {
            return 0.0;
        }

        self.distance * fade(now.saturating_duration_since(self.start), self.decay)
    }

    /// Сдвиг нарисованного места в момент `now`; после конца - ноль.
    pub fn offset(&self, now: Instant) -> f64 {
        if now >= self.end {
            return 0.0;
        }

        self.overshoot - self.remaining_distance(now)
    }

    /// Та же анимация для места, которое движется в обратную сторону и измеряется в единицах, в
    /// `unit` раз меньших.
    pub fn reversed_in_units(self, unit: f64) -> MoveAnimation {
        MoveAnimation {
            distance: -self.distance * unit,
            overshoot: -self.overshoot * unit,
            ..self
        }
    }
}

/// Разделяет движение колеса или тачпада по осям: вбок - в ячейках шириной `cell`, вниз - в строках
/// высотой `line`. Колесо с `is_sideways` прокручивает только вбок, а пальцы - по той оси, по
/// которой они сдвинулись дальше.
pub fn wheel_by_axis(
    (delta, phase): (MouseScrollDelta, TouchPhase),
    is_sideways: bool,
    (cell, line): (f64, f64),
) -> (Option<WheelInput>, Option<WheelInput>) {
    let delta = match delta {
        MouseScrollDelta::LineDelta(horizontal, vertical) if is_sideways => {
            MouseScrollDelta::LineDelta(horizontal + vertical, 0.0)
        }
        delta => delta,
    };
    let horizontal_input = match delta {
        MouseScrollDelta::LineDelta(0.0, _) => None,
        MouseScrollDelta::LineDelta(horizontal, _) => {
            Some(WheelInput::Notch(-f64::from(horizontal) * WHEEL_LINES))
        }
        // Отпущенные пальцы продолжают движение по обеим осям, поэтому о них узнают обе.
        MouseScrollDelta::PixelDelta(_) if phase == TouchPhase::Ended => {
            Some(WheelInput::FingersLifted)
        }
        MouseScrollDelta::PixelDelta(pixels) => (pixels.x.abs() > pixels.y.abs())
            .then(|| WheelInput::Fingers(-pixels.x * TOUCHPAD_SPEED / cell)),
    };
    let vertical_input = match delta {
        MouseScrollDelta::PixelDelta(_) if phase == TouchPhase::Ended => {
            Some(WheelInput::FingersLifted)
        }
        MouseScrollDelta::LineDelta(_, 0.0) => None,
        MouseScrollDelta::PixelDelta(_) if horizontal_input.is_some() => None,
        _ => Some(wheel_of(delta, phase, line)),
    };

    (horizontal_input, vertical_input)
}

/// Вычитает из накопленного `distance` целые шаги по `unit` и возвращает их число.
pub(super) fn take_whole_steps(distance: &mut f64, unit: f64) -> isize {
    let steps = (*distance / unit).trunc();
    *distance -= steps * unit;

    steps as isize
}

/// Прокрутка целыми рядами без анимации.
#[derive(Debug, Default)]
pub struct RowScroll {
    /// Накопленное движение пальцев, меньше ряда.
    distance: f64,
}

impl RowScroll {
    /// На сколько рядов сдвинуть. Щелчок колеса - один ряд, а в одном событии их бывает несколько;
    /// доли щелчка и движение пальцев накапливаются. Отпущенные пальцы накопленное сбрасывают.
    pub fn wheel(&mut self, wheel: WheelInput) -> isize {
        match wheel {
            WheelInput::Notch(lines) => {
                self.distance += lines / WHEEL_LINES;

                take_whole_steps(&mut self.distance, 1.0)
            }
            WheelInput::Fingers(lines) => {
                self.distance += lines;

                take_whole_steps(&mut self.distance, 1.0)
            }
            WheelInput::FingersLifted => {
                self.distance = 0.0;

                0
            }
        }
    }
}

/// Прокрутка тела окошка, которому мало высоты окна: в пикселях, без анимации.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BodyScroll {
    top: f32,
}

impl BodyScroll {
    pub fn top(&self) -> f32 {
        self.top
    }

    /// Прокручивает тело `body` на `distance` пикселей, не дальше его краёв.
    pub fn scroll_by(&mut self, distance: f32, body: &WindowBody) {
        self.top = (self.top + distance).clamp(0.0, body.max_scroll());
    }

    /// Прокручивает тело колесом; `line` - высота строки.
    pub fn wheel(&mut self, wheel: WheelInput, line: f32, body: &WindowBody) {
        if let WheelInput::Notch(lines) | WheelInput::Fingers(lines) = wheel {
            self.scroll_by(lines as f32 * line, body);
        }
    }

    /// Прокручивает тело ровно настолько, чтобы была видна часть от `top` до `bottom`.
    pub fn reveal(&mut self, (top, bottom): (f32, f32), body: &WindowBody) {
        let lowest_top = (bottom - body.page()).min(top);
        self.top = self.top.clamp(lowest_top, top);
        self.scroll_by(0.0, body);
    }
}

/// Остаток анимации, которую приостановили.
#[derive(Clone, Copy, Debug)]
pub struct PausedAnimation {
    distance: f64,
    decay: f64,
}

/// Размеры полосы прокрутки: высота области и ряда в пикселях, масштаб и `rows` - сколько рядов
/// бывает вверху области. У полосы прокрутки вбок высота - это её ширина, а ряд - один пиксель.
#[derive(Clone, Copy, Debug)]
pub struct ScrollbarGeometry {
    pub height: usize,
    pub line: usize,
    pub scale: f32,
    pub rows: usize,
}

impl ScrollbarGeometry {
    /// Верх и длина ползунка, когда нарисован верх `top`; `None` - прокручивать нечего.
    pub fn thumb(&self, top: f64) -> Option<(f64, f64)> {
        pepe_ui::draw::scrollbar::thumb_at((top, self.rows), (self.height, self.line), self.scale)
    }
}

/// Сколько целых рядов высотой `line` помещается в области высотой `height`; хоть один есть всегда.
pub fn page_rows(height: usize, line: usize) -> usize {
    (height / line).max(1)
}

/// Самый нижний верх области, в которой видно `page` рядов из `rows`: последний ряд стоит у её
/// нижнего края. То, что помещается целиком, не прокручивается.
pub fn max_top(rows: usize, page: usize) -> usize {
    rows.saturating_sub(page)
}

#[derive(Debug, Default)]
pub struct Scroll {
    animation: Option<MoveAnimation>,
    /// Недавнее движение пальцев, которое затухает за `VELOCITY_DECAY`, и когда оно посчитано.
    impulse: Option<(f64, Instant)>,
    /// Когда прокручивали последний раз; во время анимации - когда она кончится.
    last_scroll: Option<Instant>,
    /// `last_scroll` до начала нынешней анимации. Если её прервут до первого шага, прокрутки как бы
    /// не было, и полоса не покажется.
    previous_scroll: Option<Instant>,
    /// За какое место ползунка его держат.
    thumb_grab_offset: Option<f64>,
    hovered: bool,
}

impl Scroll {
    pub fn animation(&self) -> Option<MoveAnimation> {
        self.animation
    }

    /// Где в момент `now` нарисовано то, чьё место `position`.
    pub fn drawn_position(&self, position: f64, now: Instant) -> f64 {
        position
            + self
                .animation
                .map_or(0.0, |animation| animation.offset(now))
    }

    pub fn is_moving(&self, now: Instant) -> bool {
        self.animation.is_some_and(|animation| now < animation.end)
    }

    /// Щелчки колеса продлевают анимацию, пальцы двигают сразу, а отпущенные пальцы оставляют
    /// движение по инерции.
    pub fn wheel(&mut self, wheel: WheelInput, range: ScrollRange, now: Instant) -> f64 {
        let drawn_position = self.drawn_position(range.position, now);
        match wheel {
            WheelInput::Notch(distance) => {
                self.impulse = None;
                let notch_animation = self
                    .animation
                    .filter(|animation| animation.decay == NOTCH_DECAY);
                let remaining_distance =
                    notch_animation.map_or(0.0, |animation| animation.remaining_distance(now));

                self.start(
                    drawn_position,
                    remaining_distance + distance,
                    NOTCH_DECAY,
                    range,
                    now,
                )
            }
            WheelInput::Fingers(distance) => {
                self.impulse = Some((self.impulse(now) + distance, now));

                self.scroll_by(distance, range, now)
            }
            WheelInput::FingersLifted => {
                let distance = self.impulse(now) / VELOCITY_DECAY * INERTIA_DECAY;
                self.impulse = None;
                if distance.abs() < SCROLL_END_THRESHOLD {
                    return 0.0;
                }

                self.start(drawn_position, distance, INERTIA_DECAY, range, now)
            }
        }
    }

    /// Сдвигает на `distance` сразу и прерывает анимацию.
    pub fn scroll_by(&mut self, distance: f64, range: ScrollRange, now: Instant) -> f64 {
        let drawn_position = self.drawn_position(range.position, now);
        let target = clamp_to_range(drawn_position + distance, drawn_position, range.max);
        self.cancel_animation(now);
        if target != drawn_position {
            self.last_scroll = Some(now);
        }

        target - range.position
    }

    /// Плавно прокручивает на `lines` строк так, чтобы строка `row` осталась видна среди `page`
    /// строк.
    pub fn page(
        &mut self,
        (row, page): (f64, f64),
        lines: f64,
        range: ScrollRange,
        now: Instant,
    ) -> f64 {
        let drawn_position = self.drawn_position(range.position, now);
        let distance = follow_caret(row, drawn_position, range.max, page, lines);

        self.start(drawn_position, distance, NOTCH_DECAY, range, now)
    }

    /// Показывает отрезок от `start` до `end` в окне высотой `viewport_height`. У отрезка длиннее
    /// окна видно начало. Прерывает анимацию.
    pub fn scroll_into_view(
        &mut self,
        (start, end): (f64, f64),
        viewport_height: f64,
        position: f64,
        now: Instant,
    ) -> f64 {
        let stop_shift = self.stop(position, now);
        let shift = reveal(start, end, position + stop_shift, viewport_height);
        if shift != 0.0 {
            self.last_scroll = Some(now);
        }

        stop_shift + shift
    }

    /// Показывает ряд `row` в окне из `page` рядов, с `center` - посередине. Прерывает анимацию.
    pub fn scroll_to_row(
        &mut self,
        (row, center): (usize, bool),
        page: f64,
        ScrollRange { position, max }: ScrollRange,
        now: Instant,
    ) -> f64 {
        let drawn_position = position + self.stop(position, now);
        let visible_top = drawn_position + follow_caret(row as f64, drawn_position, max, page, 0.0);
        let top = landing_top(row, max, page as usize, visible_top, center).unwrap_or(visible_top);
        if top != drawn_position {
            self.last_scroll = Some(now);
        }

        top - position
    }

    /// Останавливает прокрутку там, где она нарисована, и сбрасывает скорость пальцев.
    pub fn stop(&mut self, position: f64, now: Instant) -> f64 {
        let shift = self.drawn_position(position, now) - position;
        self.cancel_animation(now);
        self.impulse = None;

        shift
    }

    /// Приостанавливает анимацию там, где она нарисована: место сейчас сменится не из-за прокрутки.
    /// Продолжает её `resume`.
    pub fn pause(&mut self, position: f64, now: Instant) -> (f64, Option<PausedAnimation>) {
        let shift = self.drawn_position(position, now) - position;
        let active_animation = self.animation.filter(|animation| now < animation.end);
        let paused = active_animation.map(|animation| PausedAnimation {
            distance: animation.remaining_distance(now),
            decay: animation.decay,
        });
        self.cancel_animation(now);

        (shift, paused)
    }

    pub fn resume(
        &mut self,
        paused: Option<PausedAnimation>,
        range: ScrollRange,
        now: Instant,
    ) -> f64 {
        paused.map_or(0.0, |animation| {
            self.start(
                range.position,
                animation.distance,
                animation.decay,
                range,
                now,
            )
        })
    }

    /// Содержимое скрыто: прокрутка останавливается, полоса пропадает.
    pub fn hide(&mut self, position: f64, now: Instant) -> f64 {
        let shift = self.stop(position, now);
        *self = Scroll::default();

        shift
    }

    pub fn is_bar_hovered(&self) -> bool {
        self.hovered
    }

    pub fn is_bar_held(&self) -> bool {
        self.thumb_grab_offset.is_some()
    }

    /// Ползунок тянут к высоте `y` области. Его держат за место нажатия, а если нажали мимо него -
    /// за середину.
    pub fn drag_bar(
        &mut self,
        y: f64,
        geometry: ScrollbarGeometry,
        position: f64,
        now: Instant,
    ) -> f64 {
        let drawn_position = self.drawn_position(position, now);
        let Some(thumb) = geometry.thumb(drawn_position) else {
            return 0.0;
        };
        let grab_offset = *self.thumb_grab_offset.get_or_insert_with(|| {
            let (top, length) = thumb;
            let offset_in_thumb =
                Some(y - top).filter(|grab_offset| (0.0..length).contains(grab_offset));

            offset_in_thumb.unwrap_or(length / 2.0)
        });
        let stop_shift = self.stop(position, now);
        self.last_scroll = Some(now);

        stop_shift
            + pepe_ui::draw::scrollbar::thumb_path(
                y - grab_offset,
                geometry.height,
                thumb,
                geometry.rows,
            )
    }

    pub fn release_bar(&mut self) {
        self.thumb_grab_offset = None;
    }

    /// Указатель пришёл на полосу или ушёл с неё. Время до её исчезновения отсчитывается заново.
    pub fn hover_bar(&mut self, hovered: bool, now: Instant) {
        (self.hovered, self.last_scroll) = (hovered, Some(now));
    }

    /// Видна ли полоса и без прокрутки: на ней указатель или её тянут.
    fn is_bar_in_use(&self) -> bool {
        self.is_bar_hovered() || self.is_bar_held()
    }

    /// Видимость полосы от 0 до 255.
    pub fn scrollbar_alpha(&self, now: Instant) -> u32 {
        let idle_time = self.last_scroll.map(|at| now.saturating_duration_since(at));

        bar_alpha(self.is_bar_in_use(), idle_time)
    }

    /// Когда нужен следующий кадр; `true` - до этого времени нужен и каждый кадр.
    pub fn next_redraw(&self, now: Instant) -> Option<(Instant, bool)> {
        if let Some(animation) = self.animation.filter(|animation| now < animation.end) {
            return Some((animation.end, true));
        }
        let fade_start = self.last_scroll.filter(|_| !self.is_bar_in_use())? + BAR_VISIBLE_TIME;
        let fade_end = fade_start + BAR_FADE;

        match now {
            _ if now < fade_start => Some((fade_start, false)),
            _ if now < fade_end => Some((fade_end, true)),
            _ => None,
        }
    }

    /// Начинает анимацию на `distance` от нарисованного места `drawn_position`. Само место сразу
    /// становится конечным.
    fn start(
        &mut self,
        drawn_position: f64,
        distance: f64,
        decay: f64,
        range: ScrollRange,
        now: Instant,
    ) -> f64 {
        let unlimited_target = drawn_position + distance;
        let target = clamp_to_range(unlimited_target, drawn_position, range.max);
        self.cancel_animation(now);
        self.animation = MoveAnimation::new(distance, unlimited_target - target, decay, now);
        if target != drawn_position {
            self.previous_scroll = self.last_scroll;
            self.last_scroll = Some(self.animation.map_or(now, |animation| animation.end));
        }

        target - range.position
    }

    /// Прерывает анимацию. Если она уже шла, прокрутка была в `now`, а если не успела начаться,
    /// прокрутки не было.
    fn cancel_animation(&mut self, now: Instant) {
        if let Some(animation) = self.animation.filter(|animation| now < animation.end) {
            self.last_scroll = match now > animation.start {
                true => Some(now),
                false => self.previous_scroll,
            };
        }
        self.animation = None;
    }

    fn impulse(&self, now: Instant) -> f64 {
        self.impulse.map_or(0.0, |(distance, at)| {
            distance * fade(now.saturating_duration_since(at), VELOCITY_DECAY)
        })
    }
}

/// Ограничивает `target` пределами `0..=max`. Если `current` уже за пределом, назад не возвращает.
fn clamp_to_range(target: f64, current: f64, max: f64) -> f64 {
    target.clamp(0.0, max.max(current).max(0.0))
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

    fn later_by(now: Instant, millis: u64) -> Instant {
        now + Duration::from_millis(millis)
    }

    fn assert_near(one: f64, other: f64) {
        assert!((one - other).abs() < 1e-6, "{one} {other}");
    }

    #[test]
    fn wheel_is_split_by_the_axes() {
        let split = |delta, phase, is_sideways| {
            let inputs = wheel_by_axis((delta, phase), is_sideways, (10.0, 20.0));

            [inputs.0, inputs.1].map(|input| match input {
                Some(WheelInput::Notch(lines)) => Some(("щелчок", lines)),
                Some(WheelInput::Fingers(lines)) => Some(("пальцы", lines)),
                Some(WheelInput::FingersLifted) => Some(("отпущены", 0.0)),
                None => None,
            })
        };
        let moved = TouchPhase::Moved;
        let notch = |x, y| MouseScrollDelta::LineDelta(x, y);
        let down = Some(("щелчок", WHEEL_LINES));
        assert_eq!(split(notch(0.0, -1.0), moved, false), [None, down]);
        assert_eq!(split(notch(0.0, -1.0), moved, true), [down, None]);
        assert_eq!(split(notch(-1.0, 0.0), moved, false), [down, None]);
        let fingers = |x: f64, y: f64| MouseScrollDelta::PixelDelta((x, y).into());
        let one = Some(("пальцы", TOUCHPAD_SPEED));
        assert_eq!(split(fingers(-10.0, -5.0), moved, false), [one, None]);
        assert_eq!(split(fingers(-5.0, -20.0), moved, false), [None, one]);
        let lifted = Some(("отпущены", 0.0));
        let ended = split(fingers(0.0, 0.0), TouchPhase::Ended, false);
        assert_eq!(ended, [lifted; 2]);
    }

    /// Список строк разной высоты: место и предел в пикселях.
    #[test]
    fn place_in_pixels_rolls_and_is_shown_by_its_span() {
        let (now, mut scroll) = (Instant::now(), Scroll::default());
        let mut range = ScrollRange {
            position: 0.0,
            max: 20.0,
        };
        range.position += scroll.wheel(WheelInput::Notch(3.0).times(20.0), range, now);
        assert_eq!(range.position, 20.0);
        assert_eq!(scroll.drawn_position(range.position, now), 0.0);
        assert_eq!(
            scroll.drawn_position(range.position, later_by(now, 5000)),
            20.0
        );
        let later_time = later_by(now, 5000);
        range.position += scroll.scroll_into_view((0.0, 10.0), 40.0, range.position, later_time);
        assert_eq!(range.position, 0.0);
        range.position += scroll.scroll_into_view((40.0, 60.0), 40.0, range.position, later_time);
        assert_eq!(range.position, 20.0);
        // У отрезка длиннее окна видно начало.
        range.position += scroll.scroll_into_view((5.0, 100.0), 40.0, range.position, later_time);
        assert_eq!(range.position, 5.0);
    }

    #[test]
    fn whole_rows_are_gathered_from_the_fingers() {
        let mut rows = RowScroll::default();
        assert_eq!(rows.wheel(WheelInput::Notch(3.0)), 1, "щелчок - ряд");
        assert_eq!(rows.wheel(WheelInput::Notch(-9.0)), -3, "три щелчка сразу");
        assert_eq!(rows.wheel(WheelInput::Notch(0.0)), 0, "вбок");
        assert_eq!(rows.wheel(WheelInput::Fingers(0.7)), 0);
        assert_eq!(rows.wheel(WheelInput::Fingers(1.5)), 2, "остаток - в счёт");
        assert_eq!(rows.wheel(WheelInput::FingersLifted), 0);
        assert_eq!(rows.wheel(WheelInput::Fingers(0.9)), 0, "оторванные забыты");
    }

    #[test]
    fn place_beyond_the_limit_is_not_pulled_back() {
        let (now, mut scroll) = (Instant::now(), Scroll::default());
        let range = ScrollRange {
            position: 120.0,
            max: 100.0,
        };
        assert_eq!(scroll.wheel(WheelInput::Fingers(5.0), range, now), 0.0);
        assert_eq!(scroll.wheel(WheelInput::Notch(5.0), range, now), 0.0);
        assert!(!scroll.is_moving(now));
        assert_eq!(scroll.wheel(WheelInput::Fingers(-5.0), range, now), -5.0);
    }

    /// Верх остаётся за концом текста, в котором удалили строки, а ползунок - на полосе.
    #[test]
    fn thumb_stays_on_the_bar_past_the_end() {
        let last_row = BAR.rows as f64 - 1.0;
        assert_eq!(BAR.thumb(last_row * 5.0), BAR.thumb(last_row));
    }

    #[test]
    fn thumb_is_held_where_it_was_taken() {
        let (now, mut scroll) = (Instant::now(), Scroll::default());
        let (top, length) = BAR.thumb(0.0).unwrap();
        assert_eq!(top, 0.0);
        let mut position = scroll.drag_bar(10.0, BAR, 0.0, now);
        assert_eq!(position, 0.0, "взят - стоит");
        position += scroll.drag_bar(60.0, BAR, position, now);
        assert_near(BAR.thumb(position).unwrap().0, 50.0);
        position += scroll.drag_bar(1e6, BAR, position, now);
        assert_near(position, 100.0);
        // Пока ползунок держат, полоса видна и кадров не ждёт.
        assert_eq!(scroll.scrollbar_alpha(later_by(now, 5000)), 255);
        assert_eq!(scroll.next_redraw(now), None);
        scroll.release_bar();
        assert_eq!(scroll.scrollbar_alpha(now + BAR_VISIBLE_TIME), 255);
        assert_eq!(
            scroll.scrollbar_alpha(now + BAR_VISIBLE_TIME + BAR_FADE / 2),
            127
        );
        assert_eq!(scroll.scrollbar_alpha(now + BAR_VISIBLE_TIME + BAR_FADE), 0);
        // Под указателем полоса видна, а когда он ушёл, исчезает, считая с этого времени.
        scroll.hover_bar(true, later_by(now, 4000));
        assert_eq!(scroll.scrollbar_alpha(later_by(now, 9000)), 255);
        assert_eq!(scroll.next_redraw(later_by(now, 4000)), None);
        scroll.hover_bar(false, later_by(now, 9000));
        assert_eq!(
            scroll.scrollbar_alpha(later_by(now, 9000) + BAR_VISIBLE_TIME + BAR_FADE / 2),
            127
        );

        // Нажали мимо ползунка: он берётся за середину, а анимация останавливается.
        position += scroll.wheel(
            WheelInput::Notch(-30.0),
            ScrollRange {
                position,
                max: 100.0,
            },
            now,
        );
        position += scroll.drag_bar(200.0, BAR, position, later_by(now, 16));
        assert!(!scroll.is_moving(later_by(now, 16)));
        assert_near(BAR.thumb(position).unwrap().0, 200.0 - length / 2.0);
    }

    #[test]
    fn short_text_has_no_bar_to_drag() {
        let (now, mut scroll) = (Instant::now(), Scroll::default());
        let geometry = ScrollbarGeometry { rows: 1, ..BAR };
        assert_eq!(geometry.thumb(0.0), None);
        assert_eq!(scroll.drag_bar(50.0, geometry, 0.0, now), 0.0);
        assert_eq!(scroll.scrollbar_alpha(now), 0);
    }
}
