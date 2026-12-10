//! Мышь: нажатия и отпускания, наведение, полоса прокрутки, края окна; нажатия в тексте -
//! `text_click`, протяжка выделения с автопрокруткой - `drag`, колесо и тачпад - `wheel`.

use std::time::{Duration, Instant};

pub(crate) mod commands;
pub(crate) mod drag;
mod state;
pub(crate) mod text_click;
pub(crate) mod wheel;

pub(crate) use drag::drag_speed;
pub(crate) use state::Mouse;

/// Наибольшее время между нажатиями двойного клика.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// Нажатия подряд в одно место `T`: второе - двойное, третье - тройное.
#[derive(Debug)]
pub(crate) struct Clicks<T> {
    last: Option<(Instant, T)>,
    count: usize,
}

impl<T> Default for Clicks<T> {
    fn default() -> Self {
        Self {
            last: None,
            count: 0,
        }
    }
}

impl<T: PartialEq> Clicks<T> {
    /// Нажатие в место `place` в момент `now`: которое оно подряд в это место.
    pub(crate) fn press(&mut self, now: Instant, place: T) -> usize {
        let again =
            (self.last.as_ref()).is_some_and(|(at, was)| *was == place && now - *at < DOUBLE_CLICK);
        self.count = if again { self.count + 1 } else { 1 };
        self.last = Some((now, place));

        self.count
    }

    /// Следующее нажатие считается первым.
    pub(crate) fn reset(&mut self) {
        self.last = None;
    }
}

impl crate::editor::Tabs {
    /// Доезды прокрутки листают вкладку другой панели `rolled` (`None` - вкладку с клавишами);
    /// доезд, начатый в другой вкладке, прерывается.
    pub(crate) fn set_scroll_target(&mut self, rolled: Option<usize>) {
        if self.scroll_target != rolled {
            self.scroller.stop();
            self.horizontal_scroller.stop();
            self.scroll_target = rolled;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_count_presses_in_one_place_within_the_pause() {
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let mut clicks = Clicks::default();
        assert_eq!(clicks.press(at(0), 5), 1);
        assert_eq!(clicks.press(at(100), 5), 2);
        assert_eq!(clicks.press(at(200), 5), 3);
        assert_eq!(clicks.press(at(300), 6), 1);
        assert_eq!(clicks.press(at(300) + DOUBLE_CLICK, 6), 1);
        clicks.reset();
        assert_eq!(clicks.press(at(5000), 6), 1);
    }
}
