//! Сообщение строки статуса до следующего действия и его вид.

use crate::app::ask::Never;
use crate::paint::Tone;
use msg::NoticeMsg;

pub(crate) mod msg;

#[derive(Debug, Default)]
pub(crate) struct Notice {
    text: Option<String>,
    tone: Tone,
}

impl Notice {
    pub(crate) fn show(&mut self, text: String, tone: Tone) {
        log!("сообщение: {text}");
        (self.text, self.tone) = (Some(text), tone);
    }

    /// Сообщение снято действием; `true` - оно было.
    pub(crate) fn clear(&mut self) -> bool {
        self.text.take().is_some()
    }

    pub(crate) fn get(&self) -> Option<(&str, Tone)> {
        self.text.as_deref().map(|text| (text, self.tone))
    }

    #[cfg(test)]
    pub(crate) fn text(&self) -> Option<&str> {
        self.text.as_deref()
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
