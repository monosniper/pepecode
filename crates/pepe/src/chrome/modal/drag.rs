//! Протяжка модалки за шапку: сдвиг после шага указателя.

use winit::dpi::PhysicalPosition;

/// Сдвиг `shift` модалки после шага указателя из `from` в `to`.
pub(crate) fn pulled(
    shift: (f32, f32),
    from: PhysicalPosition<f64>,
    to: PhysicalPosition<f64>,
) -> (f32, f32) {
    (
        shift.0 + (to.x - from.x) as f32,
        shift.1 + (to.y - from.y) as f32,
    )
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::chrome::Chrome;

    #[test]
    fn head_drag_moves_the_setup_and_double_press_brings_it_back() {
        let mut chrome = Chrome::new();
        let at = |x, y| PhysicalPosition::new(x, y);
        let now = Instant::now();
        chrome.head_press(now, at(100.0, 50.0));
        chrome.head_pull(at(130.0, 40.0));
        chrome.head_pull(at(160.0, 45.0));
        assert_eq!(chrome.setup.shift, (60.0, -5.0));
        assert!(chrome.stop_moving() && !chrome.moving());
        // После отпускания указатель модалку не тянет.
        assert!(!chrome.head_pull(at(400.0, 400.0)));
        assert_eq!(chrome.setup.shift, (60.0, -5.0));
        let later = now + Duration::from_secs(5);
        chrome.head_press(later, at(100.0, 50.0));
        chrome.stop_moving();
        assert!(chrome.head_press(later, at(100.0, 50.0)));
        assert_eq!(chrome.setup.shift, (0.0, 0.0));
    }
}
