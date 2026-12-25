//! Мигание курсора в тексте; фаза отсчитывается от последнего действия с курсором.

use std::time::Duration;

/// Сколько курсор виден и сколько затем скрыт.
pub const BLINK_INTERVAL: Duration = Duration::from_millis(530);

/// Виден ли курсор, который мигает уже `elapsed`.
pub fn is_caret_visible(elapsed: Duration) -> bool {
    (elapsed.as_millis() / BLINK_INTERVAL.as_millis()).is_multiple_of(2)
}

/// Через сколько от начала мигания кончится фаза, которая идёт в момент `elapsed`.
pub fn turn(elapsed: Duration) -> Duration {
    BLINK_INTERVAL * (elapsed.as_millis() / BLINK_INTERVAL.as_millis() + 1) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_is_visible_every_other_interval() {
        assert!(is_caret_visible(Duration::ZERO));
        assert!(is_caret_visible(BLINK_INTERVAL - Duration::from_millis(1)));
        assert!(!is_caret_visible(BLINK_INTERVAL));
        assert!(is_caret_visible(BLINK_INTERVAL * 2));
    }
}
