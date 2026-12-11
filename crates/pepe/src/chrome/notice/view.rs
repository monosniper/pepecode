//! Чтение `Notice` для кадра и тестов.

use crate::chrome::notice::Notice;
use crate::paint::Tone;

impl Notice {
    pub(crate) fn get(&self) -> Option<(&str, Tone)> {
        self.text.as_deref().map(|text| (text, self.tone))
    }

    #[cfg(test)]
    pub(crate) fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }
}
