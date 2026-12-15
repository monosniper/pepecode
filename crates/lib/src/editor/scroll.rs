//! Прокрутка - одна на весь редактор: текст, дерево файлов, списки окон поиска и всплывающие
//! списки. Колесо доезжает плавно, тачпад сдвигает сразу и отпускает с инерцией.

use std::time::{Duration, Instant};

use winit::event::{MouseScrollDelta, TouchPhase};

/// Строк на щелчок колеса.
pub const WHEEL_LINES: f64 = 3.0;
/// Во сколько раз путь пальцев на тачпаде длиннее пути текста.
pub const TOUCHPAD_SPEED: f64 = 1.5;

/// Время, за которое остаток доезда сокращается в e раз, в секундах.
pub const PUSH_DECAY: f64 = 0.05;
pub const INERTIA_DECAY: f64 = 0.325;
/// Время, за которое вклад движения пальцев в скорость сокращается в e раз, в секундах.
pub const VELOCITY_DECAY: f64 = 0.04;
/// Остаток доезда в строках, меньше которого движение завершается.
pub const REST_END: f64 = 0.02;

/// Путь колеса или пальцев в строках на один пункт кегля.
pub const ZOOM_LINES: f64 = 3.0;
/// Доля щипка на один пункт кегля.
pub const PINCH_STEP: f64 = 0.08;

/// Сколько полоса прокрутки видна после прокрутки и за сколько затем гаснет.
pub const BAR_HOLD: Duration = Duration::from_secs(1);
pub const BAR_FADE: Duration = Duration::from_millis(200);

/// Что сделали колесо или тачпад, в строках.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WheelInput {
    /// Щелчок колеса: путь доезда.
    Push(f64),
    /// Движение пальцев: путь сразу.
    Drag(f64),
    /// Пальцы оторваны: дальше - инерция.
    Release,
}

impl WheelInput {
    /// Путь в `unit` раз длиннее: строки в пиксели у списка строк разной высоты.
    pub fn times(self, unit: f64) -> Self {
        match self {
            WheelInput::Push(path) => WheelInput::Push(path * unit),
            WheelInput::Drag(path) => WheelInput::Drag(path * unit),
            WheelInput::Release => WheelInput::Release,
        }
    }
}

/// Прокручиваемый список: верх, дробный, и плавность. Верх - в строках у списка из строк
/// одной высоты (`wheel`, `step`, `show`, `jump`) или в пикселях у списка строк разной высоты
/// по смещениям строк (`wheel_to`, `step_to`, `reveal` с наибольшим верхом `last`).
#[derive(Debug)]
pub struct List {
    top: f64,
    scroller: Scroller,
}

impl Default for List {
    fn default() -> Self {
        Self {
            top: 0.0,
            scroller: Scroller::new(Instant::now()),
        }
    }
}

impl List {
    pub fn top(&self) -> f64 {
        self.top
    }

    /// Колесо или тачпад в момент `now` над списком из `count` строк, `page` видимых; `true` -
    /// нужен кадр.
    pub fn wheel(&mut self, wheel: WheelInput, now: Instant, count: usize, page: usize) -> bool {
        self.wheel_to(wheel, now, last(count, page))
    }

    /// Колесо или тачпад над списком с наибольшим верхом `last`, путь - в единицах верха.
    pub fn wheel_to(&mut self, wheel: WheelInput, now: Instant, last: f64) -> bool {
        let top = &mut self.top;

        self.scroller
            .feed(wheel, now, |moved| shift(top, moved, last))
    }

    /// Шаг доезда в кадре; `true` - список ещё едет.
    pub fn step(&mut self, count: usize, page: usize, now: Instant) -> bool {
        self.step_to(last(count, page), now)
    }

    /// Шаг доезда в кадре у списка с наибольшим верхом `last`.
    pub fn step_to(&mut self, last: f64, now: Instant) -> bool {
        let top = &mut self.top;

        self.scroller.animate(now, |moved| shift(top, moved, last))
    }

    /// Строка `row` видна целиком среди `page` видимых; доезд прерывается.
    pub fn show(&mut self, row: usize, page: usize) {
        self.reveal(row as f64, row as f64 + 1.0, page.max(1) as f64);
    }

    /// Отрезок от `from` до `to` виден целиком в окне высотой `view`, длиннее окна - с начала;
    /// доезд прерывается.
    pub fn reveal(&mut self, from: f64, to: f64, view: f64) {
        self.top = self.top.max(to - view).min(from).max(0.0);
        self.scroller.stop();
    }

    /// Верх на `top` строк (в пределах краёв), без доезда.
    pub fn jump(&mut self, top: f64, count: usize, page: usize) {
        self.top = top.clamp(0.0, last(count, page));
        self.scroller.stop();
    }

    /// К началу, без доезда: список сменился.
    pub fn reset(&mut self) {
        self.top = 0.0;
        self.scroller.stop();
    }
}

/// Наибольший верх списка из `count` строк при `page` видимых.
fn last(count: usize, page: usize) -> f64 {
    count.saturating_sub(page) as f64
}

/// Сдвигает верх на `path`, не дальше `0..=last`; `false` - не сдвинулся.
pub fn shift(top: &mut f64, path: f64, last: f64) -> bool {
    let moved = (*top + path).clamp(0.0, last.max(0.0));

    std::mem::replace(top, moved) != moved
}

#[derive(Debug, PartialEq)]
enum Mode {
    /// Доезд после щелчка колеса или клавиши.
    Push,
    /// Инерция после отрыва пальцев.
    Inertia,
}

/// Плавность прокрутки: доезд после щелчка колеса или клавиши и инерция после отрыва пальцев.
#[derive(Debug)]
pub struct Scroller {
    mode: Mode,
    /// Остаток доезда в строках.
    rest: f64,
    stepped: Instant,
    /// Недавний путь пальцев в строках с затуханием `VELOCITY_DECAY`.
    impulse: f64,
    touched: Instant,
}

impl Scroller {
    pub fn new(now: Instant) -> Self {
        Self {
            mode: Mode::Push,
            rest: 0.0,
            stepped: now,
            impulse: 0.0,
            touched: now,
        }
    }

    /// Щелчок колеса или клавиша: путь добавляется к доезду.
    pub fn push(&mut self, lines: f64, now: Instant) {
        if self.mode == Mode::Inertia || self.rest == 0.0 {
            self.mode = Mode::Push;
            self.rest = 0.0;
            self.stepped = now;
        }
        self.rest += lines;
        self.impulse = 0.0;
    }

    /// Движение пальцев на `lines`: доезд прерывается, путь учитывается в скорости.
    pub fn drag(&mut self, lines: f64, now: Instant) {
        self.impulse = self.impulse(now) + lines;
        self.touched = now;
        self.rest = 0.0;
    }

    /// Отрыв пальцев: скорость переходит в инерцию.
    pub fn release(&mut self, now: Instant) {
        let rest = self.impulse(now) / VELOCITY_DECAY * INERTIA_DECAY;
        self.impulse = 0.0;
        if rest.abs() >= REST_END {
            self.mode = Mode::Inertia;
            self.rest = rest;
            self.stepped = now;
        }
    }

    /// Путь доезда в строках, пройденный с прошлого шага.
    pub fn step(&mut self, now: Instant) -> f64 {
        let decay = match self.mode {
            Mode::Push => PUSH_DECAY,
            Mode::Inertia => INERTIA_DECAY,
        };
        let mut moved = self.rest * (1.0 - fade(now - self.stepped, decay));
        self.stepped = now;
        self.rest -= moved;
        if self.rest.abs() < REST_END {
            moved += self.rest;
            self.rest = 0.0;
        }

        moved
    }

    /// Прерывает доезд и забывает скорость пальцев.
    pub fn stop(&mut self) {
        self.rest = 0.0;
        self.impulse = 0.0;
    }

    pub fn is_animating(&self) -> bool {
        self.rest != 0.0
    }

    /// Колесо или тачпад: щелчок - доезд, пальцы - сразу сдвиг через `shift`, отрыв - инерция.
    /// `true` - нужен кадр.
    pub fn feed(
        &mut self,
        wheel: WheelInput,
        now: Instant,
        mut shift: impl FnMut(f64) -> bool,
    ) -> bool {
        match wheel {
            WheelInput::Push(lines) => {
                self.push(lines, now);
                lines != 0.0
            }
            WheelInput::Drag(lines) => {
                self.drag(lines, now);
                shift(lines)
            }
            WheelInput::Release => {
                self.release(now);
                self.is_animating()
            }
        }
    }

    /// Шаг доезда в кадре через `shift`; упёрлось в край - доезд прерван. `true` - ещё едет.
    pub fn animate(&mut self, now: Instant, mut shift: impl FnMut(f64) -> bool) -> bool {
        if !self.is_animating() {
            return false;
        }
        let lines = self.step(now);
        if lines != 0.0 && !shift(lines) {
            self.stop();
        }

        self.is_animating()
    }

    fn impulse(&self, now: Instant) -> f64 {
        self.impulse * fade(now - self.touched, VELOCITY_DECAY)
    }
}

/// Доля величины, оставшаяся через `elapsed` при времени затухания `decay`.
pub fn fade(elapsed: Duration, decay: f64) -> f64 {
    (-elapsed.as_secs_f64() / decay).exp()
}

/// Видимость полосы прокрутки от 0 до 255: полная, пока её держит указатель (`held`)
/// и `BAR_HOLD` после прокрутки, затем гаснет за `BAR_FADE`; `idle` - время с прокрутки.
pub fn bar_alpha(held: bool, idle: Option<Duration>) -> u32 {
    match idle {
        _ if held => 255,
        None => 0,
        Some(idle) => {
            let faded = idle.saturating_sub(BAR_HOLD).as_secs_f64() / BAR_FADE.as_secs_f64();

            (255.0 * (1.0 - faded.min(1.0))) as u32
        }
    }
}

/// Событие колеса или тачпада вдоль оси строк при строке высотой `line` пикселей.
pub fn wheel_of(delta: MouseScrollDelta, phase: TouchPhase, line: f64) -> WheelInput {
    match delta {
        MouseScrollDelta::LineDelta(_, along) => WheelInput::Push(-f64::from(along) * WHEEL_LINES),
        MouseScrollDelta::PixelDelta(_) if phase == TouchPhase::Ended => WheelInput::Release,
        MouseScrollDelta::PixelDelta(pixels) => WheelInput::Drag(-pixels.y * TOUCHPAD_SPEED / line),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_glides_within_its_edges() {
        let mut list = List::default();
        let now = Instant::now();
        assert!(list.wheel(WheelInput::Push(3.0), now, 10, 4));
        let later = now + Duration::from_secs(5);
        list.step(10, 4, later);
        assert_eq!(list.top(), 3.0);
        // Доезд за край упирается и гаснет.
        list.wheel(WheelInput::Push(30.0), later, 10, 4);
        assert!(!list.step(10, 4, later + Duration::from_secs(5)));
        assert_eq!(list.top(), 6.0);
        // Пальцы двигают сразу и дробно.
        list.wheel(WheelInput::Drag(-0.25), later, 10, 4);
        assert_eq!(list.top(), 5.75);
        list.show(0, 4);
        assert_eq!(list.top(), 0.0);
    }

    #[test]
    fn list_in_pixels_glides_reveals_spans_and_stops_at_its_last_top() {
        let mut list = List::default();
        let now = Instant::now();
        // Строки 10, 30 и 20 пикселей при окне 40: наибольший верх 20.
        let (offsets, last) = ([0.0, 10.0, 40.0, 60.0], 20.0);
        assert!(list.wheel_to(WheelInput::Push(3.0).times(20.0), now, last));
        assert!(!list.step_to(last, now + Duration::from_secs(5)));
        assert_eq!(list.top(), last);
        list.reveal(offsets[0], offsets[1], 40.0);
        assert_eq!(list.top(), 0.0);
        list.reveal(offsets[2], offsets[3], 40.0);
        assert_eq!(list.top(), 20.0);
        // Строка выше окна видна с начала.
        list.reveal(5.0, 100.0, 40.0);
        assert_eq!(list.top(), 5.0);
        assert_eq!(WheelInput::Drag(-0.5).times(20.0), WheelInput::Drag(-10.0));
    }

    const FRAME: Duration = Duration::from_micros(8333);

    /// Суммарный путь доезда и число кадров до остановки.
    fn glide(scroller: &mut Scroller, mut now: Instant) -> (f64, u32) {
        let (mut path, mut frames) = (0.0, 0);
        while scroller.is_animating() {
            now += FRAME;
            path += scroller.step(now);
            frames += 1;
        }

        (path, frames)
    }

    /// Доезд после десяти движений пальцев по полстроки с интервалом `gap` и отрыва через `pause`.
    fn flick(gap: Duration, pause: Duration) -> (f64, u32) {
        let mut now = Instant::now();
        let mut scroller = Scroller::new(now);
        for _ in 0..10 {
            now += gap;
            scroller.drag(-0.5, now);
        }
        scroller.release(now + pause);

        glide(&mut scroller, now + pause)
    }

    #[test]
    fn push_glides_exactly_the_pushed_distance() {
        let now = Instant::now();
        let mut scroller = Scroller::new(now);
        scroller.push(3.0, now);
        scroller.push(3.0, now);
        let (path, frames) = glide(&mut scroller, now);

        assert!((path - 6.0).abs() < 1e-9);
        assert!((10..60).contains(&frames), "кадров: {frames}");
    }

    #[test]
    fn opposite_pushes_return_to_the_start() {
        let now = Instant::now();
        let mut scroller = Scroller::new(now);
        scroller.push(45.0, now);
        let path = scroller.step(now + FRAME * 3);
        scroller.push(-45.0, now + FRAME * 3);

        assert!((path + glide(&mut scroller, now + FRAME * 3).0).abs() < 1e-9);
    }

    #[test]
    fn step_without_elapsed_time_does_not_move_and_after_a_long_pause_finishes() {
        let now = Instant::now();
        let mut scroller = Scroller::new(now);
        scroller.push(3.0, now);

        assert_eq!(scroller.step(now), 0.0);
        assert!((scroller.step(now + Duration::from_secs(5)) - 3.0).abs() < 1e-9);
        assert!(!scroller.is_animating());
    }

    #[test]
    fn release_after_a_fast_drag_keeps_moving_in_its_direction() {
        let (path, frames) = flick(FRAME, Duration::ZERO);

        assert!((-25.0..-10.0).contains(&path), "путь: {path}");
        assert!(frames > 60, "кадров: {frames}");
    }

    #[test]
    fn events_handled_in_a_burst_glide_no_further_than_their_path_allows() {
        let (path, _) = flick(Duration::from_micros(10), Duration::ZERO);
        let limit = 10.0 * 0.5 / VELOCITY_DECAY * INERTIA_DECAY;

        assert!(path.abs() <= limit + 1e-9, "путь: {path}");
    }

    #[test]
    fn release_after_a_pause_does_not_glide() {
        assert_eq!(flick(FRAME, Duration::from_millis(300)), (0.0, 0));
    }

    #[test]
    fn release_without_a_drag_does_not_glide() {
        let now = Instant::now();
        let mut scroller = Scroller::new(now);
        scroller.release(now);
        scroller.release(now);

        assert!(!scroller.is_animating());
    }

    #[test]
    fn drag_interrupts_the_glide_and_push_interrupts_the_inertia() {
        let now = Instant::now();
        let mut scroller = Scroller::new(now);
        scroller.push(3.0, now);
        scroller.drag(0.5, now);
        assert!(!scroller.is_animating());

        scroller.release(now);
        assert!(scroller.is_animating());
        scroller.push(-3.0, now);
        assert!((glide(&mut scroller, now).0 - -3.0).abs() < 1e-9);
    }

    #[test]
    fn bar_is_shown_while_held_and_fades_after_the_scroll() {
        assert_eq!(bar_alpha(false, None), 0);
        assert_eq!(bar_alpha(true, None), 255);
        assert_eq!(bar_alpha(true, Some(BAR_HOLD * 9)), 255);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD)), 255);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD + BAR_FADE / 2)), 127);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD + BAR_FADE)), 0);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD * 9)), 0);
    }
}
