//! Прокрутка - одна на весь редактор: текст, дерево файлов, списки окон поиска и всплывающие
//! списки. Колесо доезжает плавно, тачпад сдвигает сразу и отпускает с инерцией.

use std::time::{Duration, Instant};

use winit::event::{MouseScrollDelta, TouchPhase};

/// Строк на щелчок колеса.
pub const WHEEL_LINES: f64 = 3.0;
/// Во сколько раз путь пальцев на тачпаде длиннее пути текста.
pub const TOUCHPAD_SPEED: f64 = 1.5;

/// Время, за которое остаток доезда сокращается в e раз, в секундах.
const PUSH_DECAY: f64 = 0.05;
const INERTIA_DECAY: f64 = 0.325;
/// Время, за которое вклад движения пальцев в скорость сокращается в e раз, в секундах.
const VELOCITY_DECAY: f64 = 0.04;
/// Остаток доезда в строках, меньше которого движение завершается.
const REST_END: f64 = 0.02;

/// Что сделали колесо или тачпад, в строках.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wheel {
    /// Щелчок колеса: путь доезда.
    Push(f64),
    /// Движение пальцев: путь сразу.
    Drag(f64),
    /// Пальцы оторваны: дальше - инерция.
    Release,
}

/// Событие колеса или тачпада вдоль оси строк при строке высотой `line` пикселей.
pub fn wheel(delta: MouseScrollDelta, phase: TouchPhase, line: f64) -> Wheel {
    match delta {
        MouseScrollDelta::LineDelta(_, along) => Wheel::Push(-f64::from(along) * WHEEL_LINES),
        MouseScrollDelta::PixelDelta(_) if phase == TouchPhase::Ended => Wheel::Release,
        MouseScrollDelta::PixelDelta(pixels) => Wheel::Drag(-pixels.y * TOUCHPAD_SPEED / line),
    }
}

/// Прокручиваемый список: верх в строках, дробный, и плавность.
pub struct List {
    top: f64,
    glide: Scroller,
}

impl Default for List {
    fn default() -> Self {
        Self {
            top: 0.0,
            glide: Scroller::new(Instant::now()),
        }
    }
}

impl List {
    pub fn top(&self) -> f64 {
        self.top
    }

    /// Номер строки под точкой `y` от верха списка при строке высотой `line`.
    pub fn row_at(&self, y: f64, line: f64) -> usize {
        (y / line + self.top).max(0.0) as usize
    }

    /// Колесо или тачпад над списком из `count` строк, `page` видимых; `true` - нужен кадр.
    pub fn wheel(&mut self, wheel: Wheel, count: usize, page: usize) -> bool {
        let (top, last) = (&mut self.top, last(count, page));

        self.glide
            .feed(wheel, Instant::now(), |lines| shift(top, lines, last))
    }

    /// Шаг доезда в кадре; `true` - список ещё едет.
    pub fn step(&mut self, count: usize, page: usize, now: Instant) -> bool {
        let (top, last) = (&mut self.top, last(count, page));

        self.glide.glide(now, |lines| shift(top, lines, last))
    }

    /// Строка `row` видна целиком среди `page` видимых; доезд прерывается.
    pub fn show(&mut self, row: usize, page: usize) {
        let (row, page) = (row as f64, page.max(1) as f64);
        self.top = self.top.clamp((row + 1.0 - page).max(0.0), row);
        self.glide.stop();
    }

    /// Верх на `top` строк (в пределах краёв), без доезда.
    pub fn jump(&mut self, top: f64, count: usize, page: usize) {
        self.top = top.clamp(0.0, last(count, page));
        self.glide.stop();
    }

    /// К началу, без доезда: список сменился.
    pub fn reset(&mut self) {
        self.top = 0.0;
        self.glide.stop();
    }
}

/// Наибольший верх списка из `count` строк при `page` видимых.
fn last(count: usize, page: usize) -> f64 {
    count.saturating_sub(page) as f64
}

/// Сдвигает верх на `lines`, не дальше `0..=last`; `false` - не сдвинулся.
fn shift(top: &mut f64, lines: f64, last: f64) -> bool {
    let moved = (*top + lines).clamp(0.0, last);

    std::mem::replace(top, moved) != moved
}

#[derive(PartialEq)]
enum Glide {
    /// Доезд после щелчка колеса или клавиши.
    Push,
    /// Инерция после отрыва пальцев.
    Inertia,
}

/// Плавность прокрутки: доезд после щелчка колеса или клавиши и инерция после отрыва пальцев.
pub struct Scroller {
    glide: Glide,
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
            glide: Glide::Push,
            rest: 0.0,
            stepped: now,
            impulse: 0.0,
            touched: now,
        }
    }

    /// Щелчок колеса или клавиша: путь добавляется к доезду.
    pub fn push(&mut self, lines: f64, now: Instant) {
        if self.glide == Glide::Inertia || self.rest == 0.0 {
            self.glide = Glide::Push;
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
            self.glide = Glide::Inertia;
            self.rest = rest;
            self.stepped = now;
        }
    }

    /// Путь доезда в строках, пройденный с прошлого шага.
    pub fn step(&mut self, now: Instant) -> f64 {
        let decay = match self.glide {
            Glide::Push => PUSH_DECAY,
            Glide::Inertia => INERTIA_DECAY,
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

    pub fn is_gliding(&self) -> bool {
        self.rest != 0.0
    }

    /// Колесо или тачпад: щелчок - доезд, пальцы - сразу сдвиг через `shift`, отрыв - инерция.
    /// `true` - нужен кадр.
    pub fn feed(&mut self, wheel: Wheel, now: Instant, mut shift: impl FnMut(f64) -> bool) -> bool {
        match wheel {
            Wheel::Push(lines) => {
                self.push(lines, now);
                lines != 0.0
            }
            Wheel::Drag(lines) => {
                self.drag(lines, now);
                shift(lines)
            }
            Wheel::Release => {
                self.release(now);
                self.is_gliding()
            }
        }
    }

    /// Шаг доезда в кадре через `shift`; упёрлось в край - доезд прерван. `true` - ещё едет.
    pub fn glide(&mut self, now: Instant, mut shift: impl FnMut(f64) -> bool) -> bool {
        if !self.is_gliding() {
            return false;
        }
        let lines = self.step(now);
        if lines != 0.0 && !shift(lines) {
            self.stop();
        }

        self.is_gliding()
    }

    fn impulse(&self, now: Instant) -> f64 {
        self.impulse * fade(now - self.touched, VELOCITY_DECAY)
    }
}

/// Доля величины, оставшаяся через `elapsed` при времени затухания `decay`.
fn fade(elapsed: Duration, decay: f64) -> f64 {
    (-elapsed.as_secs_f64() / decay).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_glides_within_its_edges() {
        let mut list = List::default();
        assert!(list.wheel(Wheel::Push(3.0), 10, 4));
        let later = Instant::now() + Duration::from_secs(5);
        list.step(10, 4, later);
        assert_eq!(list.top(), 3.0);
        // Доезд за край упирается и гаснет.
        list.wheel(Wheel::Push(30.0), 10, 4);
        assert!(!list.step(10, 4, later + Duration::from_secs(5)));
        assert_eq!(list.top(), 6.0);
        // Пальцы двигают сразу и дробно.
        list.wheel(Wheel::Drag(-0.25), 10, 4);
        assert_eq!(list.top(), 5.75);
        assert_eq!(list.row_at(10.0, 20.0), 6);
        list.show(0, 4);
        assert_eq!(list.top(), 0.0);
    }

    const FRAME: Duration = Duration::from_micros(8333);

    /// Суммарный путь доезда и число кадров до остановки.
    fn glide(scroller: &mut Scroller, mut now: Instant) -> (f64, u32) {
        let (mut path, mut frames) = (0.0, 0);
        while scroller.is_gliding() {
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
        assert!(!scroller.is_gliding());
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

        assert!(!scroller.is_gliding());
    }

    #[test]
    fn drag_interrupts_the_glide_and_push_interrupts_the_inertia() {
        let now = Instant::now();
        let mut scroller = Scroller::new(now);
        scroller.push(3.0, now);
        scroller.drag(0.5, now);
        assert!(!scroller.is_gliding());

        scroller.release(now);
        assert!(scroller.is_gliding());
        scroller.push(-3.0, now);
        assert!((glide(&mut scroller, now).0 - -3.0).abs() < 1e-9);
    }
}
