//! Прокрутка - одна на весь редактор: текст, дерево файлов, списки окон поиска и всплывающие
//! списки. Колесо доезжает плавно, тачпад сдвигает сразу и отпускает с инерцией.

use std::time::Duration;

use winit::event::{MouseScrollDelta, TouchPhase};

/// Строк на щелчок колеса.
pub const WHEEL_LINES: f64 = 3.0;
/// Во сколько раз путь пальцев на тачпаде длиннее пути текста.
pub const TOUCHPAD_SPEED: f64 = 1.5;

/// Время, за которое остаток плавной прокрутки сокращается в e раз, в секундах.
pub const NOTCH_DECAY: f64 = 0.05;
pub const INERTIA_DECAY: f64 = 0.325;
/// Время, за которое вклад движения пальцев в скорость сокращается в e раз, в секундах.
pub const VELOCITY_DECAY: f64 = 0.04;
/// Остаток плавной прокрутки в строках, меньше которого движение завершается.
pub const SCROLL_END_THRESHOLD: f64 = 0.02;

/// Путь колеса или пальцев в строках на один пункт кегля.
pub const ZOOM_LINES: f64 = 3.0;
/// Доля жеста масштаба на один пункт кегля.
pub const PINCH_STEP: f64 = 0.08;

/// Сколько полоса прокрутки видна после прокрутки и за сколько затем исчезает.
pub const BAR_VISIBLE_TIME: Duration = Duration::from_secs(1);
pub const BAR_FADE: Duration = Duration::from_millis(200);

/// Что сделали колесо или тачпад, в строках.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WheelInput {
    /// Щелчок колеса: путь плавной прокрутки.
    Notch(f64),
    /// Движение пальцев: путь сразу.
    Fingers(f64),
    /// Пальцы оторваны: дальше - инерция.
    FingersLifted,
}

impl WheelInput {
    /// Путь в `unit` раз длиннее: строки в пиксели у списка строк разной высоты.
    pub fn times(self, unit: f64) -> Self {
        match self {
            WheelInput::Notch(path) => WheelInput::Notch(path * unit),
            WheelInput::Fingers(path) => WheelInput::Fingers(path * unit),
            WheelInput::FingersLifted => WheelInput::FingersLifted,
        }
    }
}

/// Доля величины, оставшаяся через `elapsed` при времени затухания `decay`.
pub fn fade(elapsed: Duration, decay: f64) -> f64 {
    (-elapsed.as_secs_f64() / decay).exp()
}

/// Видимость полосы прокрутки от 0 до 255: полная, пока её держит указатель (`held`)
/// и `BAR_VISIBLE_TIME` после прокрутки, затем исчезает за `BAR_FADE`; `idle` - время с прокрутки.
pub fn bar_alpha(held: bool, idle: Option<Duration>) -> u32 {
    match idle {
        _ if held => 255,
        None => 0,
        Some(idle) => {
            let faded =
                idle.saturating_sub(BAR_VISIBLE_TIME).as_secs_f64() / BAR_FADE.as_secs_f64();

            (255.0 * (1.0 - faded.min(1.0))) as u32
        }
    }
}

/// Событие колеса или тачпада вдоль оси строк при строке высотой `line` пикселей.
pub fn wheel_of(delta: MouseScrollDelta, phase: TouchPhase, line: f64) -> WheelInput {
    match delta {
        MouseScrollDelta::LineDelta(_, along) => WheelInput::Notch(-f64::from(along) * WHEEL_LINES),
        MouseScrollDelta::PixelDelta(_) if phase == TouchPhase::Ended => WheelInput::FingersLifted,
        MouseScrollDelta::PixelDelta(pixels) => {
            WheelInput::Fingers(-pixels.y * TOUCHPAD_SPEED / line)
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
