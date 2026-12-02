use std::time::{Duration, Instant};

/// Время, за которое остаток доезда сокращается в e раз, в секундах.
const PUSH_DECAY: f64 = 0.05;
const INERTIA_DECAY: f64 = 0.325;
/// Время, за которое вклад движения пальцев в скорость сокращается в e раз, в секундах.
const VELOCITY_DECAY: f64 = 0.04;
/// Остаток доезда в строках, меньше которого движение завершается.
const REST_END: f64 = 0.02;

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
