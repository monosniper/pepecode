//! Прокрутка, общая для всего редактора: текста, дерева файлов, списков окон поиска и всплывающих
//! списков. Колесо прокручивает плавно, тачпад - сразу и с инерцией после отпускания.

use std::time::Duration;

use winit::event::{MouseScrollDelta, TouchPhase};

/// Строк на щелчок колеса.
pub const WHEEL_LINES: f64 = 3.0;
/// Во сколько раз текст сдвигается дальше, чем пальцы на тачпаде.
pub const TOUCHPAD_SPEED: f64 = 1.5;

/// Время, за которое остаток плавной прокрутки сокращается в e раз, в секундах.
pub const NOTCH_DECAY: f64 = 0.05;
pub const INERTIA_DECAY: f64 = 0.325;
/// Время, за которое вклад движения пальцев в скорость сокращается в e раз, в секундах.
pub const VELOCITY_DECAY: f64 = 0.04;
/// Остаток плавной прокрутки в строках, при котором движение считается законченным.
pub const SCROLL_END_THRESHOLD: f64 = 0.02;

/// На сколько строк провести колесом или пальцами, чтобы размер шрифта изменился на пункт.
pub const ZOOM_LINES: f64 = 3.0;
/// Какая доля жеста масштаба меняет размер шрифта на пункт.
pub const PINCH_STEP: f64 = 0.08;

/// Сколько полоса прокрутки видна после прокрутки и за сколько затем исчезает.
pub const BAR_VISIBLE_TIME: Duration = Duration::from_secs(1);
pub const BAR_FADE: Duration = Duration::from_millis(200);

/// Что сделали колесо или тачпад, в строках.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WheelInput {
    /// Щелчок колеса: на это расстояние прокрутка доедет плавно.
    Notch(f64),
    /// Движение пальцев: прокрутка сдвигается сразу.
    Fingers(f64),
    /// Пальцы оторваны от тачпада: дальше прокрутка идёт по инерции.
    FingersLifted,
}

impl WheelInput {
    /// Умножает путь на `factor`: так строки переводятся в пиксели у списка со строками разной
    /// высоты.
    pub fn times(self, factor: f64) -> Self {
        match self {
            WheelInput::Notch(path) => WheelInput::Notch(path * factor),
            WheelInput::Fingers(path) => WheelInput::Fingers(path * factor),
            WheelInput::FingersLifted => WheelInput::FingersLifted,
        }
    }
}

/// Какая доля величины остаётся через `elapsed`, если она затухает со временем `decay`.
pub fn fade(elapsed: Duration, decay: f64) -> f64 {
    (-elapsed.as_secs_f64() / decay).exp()
}

/// Непрозрачность полосы прокрутки от 0 до 255. Полоса видна полностью, пока её держит указатель
/// (`is_held`) и ещё `BAR_VISIBLE_TIME` после прокрутки, затем исчезает за `BAR_FADE`; `idle` -
/// время с последней прокрутки.
pub fn bar_alpha(is_held: bool, idle: Option<Duration>) -> u32 {
    match idle {
        _ if is_held => 255,
        None => 0,
        Some(idle) => {
            let faded_share =
                idle.saturating_sub(BAR_VISIBLE_TIME).as_secs_f64() / BAR_FADE.as_secs_f64();

            (255.0 * (1.0 - faded_share.min(1.0))) as u32
        }
    }
}

/// Переводит вертикальное движение колеса или тачпада в строки высотой `line_height` пикселей.
pub fn wheel_of(delta: MouseScrollDelta, phase: TouchPhase, line_height: f64) -> WheelInput {
    match delta {
        MouseScrollDelta::LineDelta(_, notches) => {
            WheelInput::Notch(-f64::from(notches) * WHEEL_LINES)
        }
        MouseScrollDelta::PixelDelta(_) if phase == TouchPhase::Ended => WheelInput::FingersLifted,
        MouseScrollDelta::PixelDelta(pixels) => {
            WheelInput::Fingers(-pixels.y * TOUCHPAD_SPEED / line_height)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_is_shown_while_held_and_fades_after_the_scroll() {
        assert_eq!(bar_alpha(false, None), 0);
        assert_eq!(bar_alpha(true, None), 255);
        assert_eq!(bar_alpha(true, Some(BAR_VISIBLE_TIME * 9)), 255);
        assert_eq!(bar_alpha(false, Some(BAR_VISIBLE_TIME)), 255);
        assert_eq!(bar_alpha(false, Some(BAR_VISIBLE_TIME + BAR_FADE / 2)), 127);
        assert_eq!(bar_alpha(false, Some(BAR_VISIBLE_TIME + BAR_FADE)), 0);
        assert_eq!(bar_alpha(false, Some(BAR_VISIBLE_TIME * 9)), 0);
    }
}
