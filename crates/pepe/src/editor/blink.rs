//! Мигание курсора текста: окно в фокусе, с какого времени курсор мигает, виден ли он в
//! последнем кадре и когда сменится фаза.

use crate::app::ask::Never;
use std::time::{Duration, Instant};

/// Время, которое мигающий курсор виден и на которое затем скрыт.
pub(crate) const BLINK: Duration = Duration::from_millis(530);

#[derive(Debug)]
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
            start: crate::app::clock(),
            visible: true,
            due: None,
        }
    }
}

impl Blink {
    /// Действие с курсором: он виден и мигает заново.
    pub(crate) fn restart(&mut self) {
        self.start = crate::app::clock();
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

/// Имя срока в трассе.
const BLINK_DEADLINE: &str = "мигание курсора";

impl crate::app::Component for Blink {
    const PART: crate::app::Part = crate::app::Part::Blink;
    type Msg = crate::app::Silent<Self>;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {
        msg.never()
    }

    /// Показан другой текст: курсор мигает заново.
    fn on_fact(
        &mut self,
        fact: &crate::app::Fact,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
        if let crate::app::Fact::Shown { .. } | crate::app::Fact::Caret(_) = fact {
            self.restart();
        }
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.due.map(|at| (at, BLINK_DEADLINE))
    }

    fn on_deadline(&mut self, _: Instant, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        self.due = None;
        fx.redraw();
    }

    fn reset_after_panic(&mut self) {
        self.restart();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Component;
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    #[test]
    fn reset_after_panic_on_shown_keeps_the_focus() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Blink, Step::Fact("Shown"));
            h.key("Ctrl+Tab");
        };
        let h = scenario!(
            Blink,
            scene: |s: Scene| s.project(&[("a.txt", "а"), ("b.txt", "б")]).open("a.txt").open("b.txt"),
            steps: fall,
        );
        assert!(h.view::<Blink>().visible());
        h.copies_agree();
    }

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
        assert_eq!(blink.next_deadline().map(|(at, _)| at), Some(now + BLINK));
        blink.frame(false, now);
        assert_eq!(blink.next_deadline().map(|(at, _)| at), None);
        blink.focus(false);
        blink.frame(true, now);
        assert_eq!(blink.next_deadline().map(|(at, _)| at), None);
    }
}
