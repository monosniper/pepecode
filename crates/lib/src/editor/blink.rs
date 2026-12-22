//! Мигание курсора текста по времени с последнего действия с ним.

use std::time::Duration;

/// Время, которое мигающий курсор виден и на которое затем скрыт.
pub const BLINK_INTERVAL: Duration = Duration::from_millis(530);

/// Виден ли курсор, мигающий `elapsed`: в окне без фокуса виден всегда.
pub fn is_caret_visible(focused: bool, elapsed: Duration) -> bool {
    !focused || (elapsed.as_millis() / BLINK_INTERVAL.as_millis()).is_multiple_of(2)
}

/// Когда от начала мигания сменится фаза, в которой курсор после `elapsed`.
pub fn turn(elapsed: Duration) -> Duration {
    BLINK_INTERVAL * (elapsed.as_millis() / BLINK_INTERVAL.as_millis() + 1) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_blinks_only_in_a_focused_window() {
        assert!(is_caret_visible(true, Duration::ZERO));
        assert!(is_caret_visible(
            true,
            BLINK_INTERVAL - Duration::from_millis(1)
        ));
        assert!(!is_caret_visible(true, BLINK_INTERVAL));
        assert!(is_caret_visible(true, BLINK_INTERVAL * 2));
        assert!(is_caret_visible(false, BLINK_INTERVAL));
    }
}
