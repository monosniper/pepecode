//! Мигание курсора текста по времени с последнего действия с ним.

use std::time::Duration;

/// Время, которое мигающий курсор виден и на которое затем скрыт.
pub const BLINK: Duration = Duration::from_millis(530);

/// Виден ли курсор, мигающий `elapsed`: в окне без фокуса виден всегда.
pub fn caret(focused: bool, elapsed: Duration) -> bool {
    !focused || (elapsed.as_millis() / BLINK.as_millis()).is_multiple_of(2)
}

/// Когда от начала мигания сменится фаза, в которой курсор после `elapsed`.
pub fn turn(elapsed: Duration) -> Duration {
    BLINK * (elapsed.as_millis() / BLINK.as_millis() + 1) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_blinks_only_in_a_focused_window() {
        assert!(caret(true, Duration::ZERO));
        assert!(caret(true, BLINK - Duration::from_millis(1)));
        assert!(!caret(true, BLINK));
        assert!(caret(true, BLINK * 2));
        assert!(caret(false, BLINK));
    }
}
