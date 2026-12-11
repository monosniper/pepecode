//! Сообщение строки статуса до следующего действия и его вид.

use crate::app::ask::Never;
use crate::paint::Tone;
use msg::NoticeMsg;

pub(crate) mod msg;
pub(crate) mod view;

#[derive(Debug, Default)]
pub(crate) struct Notice {
    text: Option<String>,
    tone: Tone,
}

impl Notice {
    fn show(&mut self, text: String, tone: Tone) {
        log!("сообщение: {text}");
        (self.text, self.tone) = (Some(text), tone);
    }

    /// Сообщение снято действием; `true` - оно было.
    fn clear(&mut self) -> bool {
        self.text.take().is_some()
    }
}

impl crate::app::Component for Notice {
    const PART: crate::app::Part = crate::app::Part::Notice;
    type Msg = NoticeMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        match msg {
            NoticeMsg::Show(text) => self.show(text, Tone::Plain),
            NoticeMsg::Fail(text) => self.show(text, Tone::Error),
            NoticeMsg::Done(text) => self.show(text, Tone::Done),
            NoticeMsg::Clear if self.clear() => {}
            NoticeMsg::Clear => return,
        }
        fx.redraw();
    }

    fn on_fact(
        &mut self,
        _: &crate::app::Fact,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    fn next_deadline(&self) -> Option<(std::time::Instant, &'static str)> {
        None
    }

    fn on_deadline(
        &mut self,
        _: std::time::Instant,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
    }

    fn reset_after_panic(&mut self) {
        self.text = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    /// `Notice` упал на сообщении: прежнее и упавшее сообщения сняты, в строке - сообщение
    /// исполнителя о сбое.
    #[test]
    fn reset_after_panic_on_fail_shows_the_failure() {
        let fall = |h: &mut Harness| {
            h.send(Part::Texts, NoticeMsg::Show("было".into()));
            h.panic_in(Part::Notice, Step::Msg("Fail"));
            h.send(Part::Texts, NoticeMsg::Fail("упало".into()));
        };
        let h = scenario!(Notice, scene: |s: Scene| s, steps: fall);
        let failure = (crate::infra::guard::NOTICE, Tone::Error);
        assert_eq!(h.view::<Notice>().get(), Some(failure));
        h.copies_agree();
    }
}
