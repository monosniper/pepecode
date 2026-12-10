//! Сообщение строки статуса до следующего действия и его вид.

use crate::paint::Tone;

#[derive(Default)]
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
    fn name(&self) -> &'static str {
        "notice"
    }

    fn next_deadline(&self) -> Option<std::time::Instant> {
        None
    }

    fn on_deadline(&mut self, _: std::time::Instant, _: &mut crate::app::Effects) {}

    fn reset_after_panic(&mut self, _: &mut crate::app::Effects) {
        self.text = None;
    }
}
