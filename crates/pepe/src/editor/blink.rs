//! Мигание курсора текста: окно в фокусе, с какого времени курсор мигает, виден ли он в
//! последнем кадре и когда сменится фаза.

use std::time::{Duration, Instant};

use crate::app::{Component, Effects};

/// Время, которое мигающий курсор виден и на которое затем скрыт.
pub(crate) const BLINK: Duration = Duration::from_millis(530);

pub(crate) struct Blink {
    focused: bool,
    /// Время последнего действия с курсором: от него отсчитывается мигание.
    start: Instant,
    /// Виден ли курсор в последнем кадре.
    visible: bool,
    /// Когда нужен кадр: сменится фаза или курсор только что сдвинули.
    due: Option<Instant>,
}

impl Default for Blink {
    fn default() -> Self {
        Self {
            focused: false,
            start: Instant::now(),
            visible: true,
            due: None,
        }
    }
}

impl Blink {
    /// Действие с курсором: он виден и мигает заново.
    pub(crate) fn restart(&mut self) {
        self.start = Instant::now();
        self.due = Some(self.start);
    }

    /// Окно получило или потеряло фокус.
    pub(crate) fn focus(&mut self, focused: bool) {
        self.focused = focused;
        self.restart();
    }

    /// Виден ли курсор в последнем кадре.
    pub(crate) fn visible(&self) -> bool {
        self.visible
    }

    /// Кадр к `now`: курсор рисуется (`drawn`) - виден ли он в фазе мигания; следующий кадр
    /// нужен к смене фазы.
    pub(crate) fn frame(&mut self, drawn: bool, now: Instant) {
        let elapsed = now - self.start;
        self.visible = drawn && caret(self.focused, elapsed);
        self.due = (drawn && self.focused).then(|| {
            let phases = elapsed.as_millis() / BLINK.as_millis() + 1;

            self.start + BLINK * phases as u32
        });
    }

    #[cfg(test)]
    pub(crate) fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }
}

/// Виден ли курсор, мигающий `elapsed`: в окне без фокуса виден всегда.
pub(crate) fn caret(focused: bool, elapsed: Duration) -> bool {
    !focused || (elapsed.as_millis() / BLINK.as_millis()).is_multiple_of(2)
}

impl Component for Blink {
    fn name(&self) -> &'static str {
        "blink"
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.due
    }

    fn on_deadline(&mut self, _: Instant, fx: &mut Effects) {
        self.due = None;
        fx.redraw();
    }

    fn reset_after_panic(&mut self, fx: &mut Effects) {
        self.restart();
        fx.redraw();
    }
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

    #[test]
    fn next_frame_is_due_at_the_phase_change_only_where_the_caret_is_drawn() {
        let mut blink = Blink::default();
        blink.focus(true);
        let now = blink.start;
        blink.frame(true, now);
        assert_eq!(blink.next_deadline(), Some(now + BLINK));
        blink.frame(false, now);
        assert_eq!(blink.next_deadline(), None);
        blink.focus(false);
        blink.frame(true, now);
        assert_eq!(blink.next_deadline(), None);
    }
}
