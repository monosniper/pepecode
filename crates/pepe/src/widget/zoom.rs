//! Размер кода колесом с Ctrl и жестом масштаба. Движение накапливается, пока не наберётся целый
//! шаг.

use pepe_lib::editor::scroll::{PINCH_STEP, WheelInput, ZOOM_LINES};
use winit::event::TouchPhase;

use super::scroll;

#[derive(Debug, Default)]
pub struct Zoom {
    /// Накопленное движение колеса в строках, меньше шага.
    wheel: f64,
    /// Накопленный жест масштаба, меньше шага.
    pinch: f64,
}

/// Вычитает из `distance` целые шаги и возвращает их; `None` - на шаг ещё не набралось.
fn take_whole_steps(distance: &mut f64, unit: f64) -> Option<i32> {
    let steps = scroll::take_whole_steps(distance, unit) as i32;

    (steps != 0).then_some(steps)
}

impl Zoom {
    /// Щелчок колеса и пачка щелчков в одном событии - один шаг; доли щелчка плавного колеса и
    /// движение пальцев накапливаются. От себя - крупнее.
    pub fn wheel(&mut self, wheel: WheelInput) -> Option<i32> {
        match wheel {
            // Колесо наклонили вбок.
            WheelInput::Notch(0.0) => {}
            WheelInput::Notch(lines) => {
                // Накопленное в другую сторону щелчка не отнимает.
                if self.wheel * lines > 0.0 {
                    self.wheel = 0.0;
                }
                self.wheel -= lines.clamp(-ZOOM_LINES, ZOOM_LINES);
            }
            WheelInput::Fingers(lines) => self.wheel -= lines,
            WheelInput::FingersLifted => self.wheel = 0.0,
        }

        take_whole_steps(&mut self.wheel, ZOOM_LINES)
    }

    pub fn pinch(&mut self, delta: f64, phase: TouchPhase) -> Option<i32> {
        match phase {
            TouchPhase::Moved => self.pinch += delta,
            _ => self.pinch = 0.0,
        }

        take_whole_steps(&mut self.pinch, PINCH_STEP)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_is_gathered_into_steps_and_forgotten_with_the_fingers() {
        let mut zoom = Zoom::default();
        assert_eq!(zoom.wheel(WheelInput::Notch(-9.0)), Some(1), "щелчок - шаг");
        assert_eq!(zoom.wheel(WheelInput::Notch(3.0)), Some(-1));
        assert_eq!(zoom.wheel(WheelInput::Notch(-0.0)), None, "вбок");
        assert_eq!(zoom.wheel(WheelInput::Fingers(2.0)), None);
        assert_eq!(zoom.wheel(WheelInput::Fingers(2.0)), Some(-1));
        assert_eq!(
            zoom.wheel(WheelInput::Fingers(-6.5)),
            Some(1),
            "остаток - в счёт"
        );
        assert_eq!(zoom.wheel(WheelInput::Fingers(5.0)), None);
        assert_eq!(zoom.wheel(WheelInput::FingersLifted), None);
        assert_eq!(zoom.wheel(WheelInput::Fingers(2.5)), None);

        assert_eq!(
            zoom.wheel(WheelInput::Notch(-3.0)),
            Some(1),
            "после пальцев"
        );

        assert_eq!(zoom.pinch(0.05, TouchPhase::Moved), None);
        assert_eq!(zoom.pinch(0.05, TouchPhase::Moved), Some(1));
        assert_eq!(zoom.pinch(-0.2, TouchPhase::Moved), Some(-2));
        zoom.pinch(0.07, TouchPhase::Moved);
        assert_eq!(zoom.pinch(0.0, TouchPhase::Ended), None);
        assert_eq!(zoom.pinch(0.07, TouchPhase::Moved), None);
    }

    /// Плавное колесо передаёт один щелчок частями.
    #[test]
    fn parts_of_a_notch_make_one_step() {
        let mut zoom = Zoom::default();
        let part = WheelInput::Notch(-ZOOM_LINES / 4.0);
        let steps: Vec<_> = (0..8).map(|_| zoom.wheel(part)).collect();
        let (none, one) = (None, Some(1));
        assert_eq!(steps, [none, none, none, one, none, none, none, one]);
        zoom.wheel(part);
        assert_eq!(zoom.wheel(WheelInput::Notch(ZOOM_LINES)), Some(-1), "назад");
    }
}
