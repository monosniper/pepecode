//! Что сказать человеку: текст или фраза интерфейса.

use std::{
    fmt::{self, Display},
    sync::Arc,
};

use super::{Phrase, UiText, t};

/// Слова интерфейса, составленные при показе (`Display`).
#[derive(Clone, Debug, PartialEq)]
pub enum Wording {
    Text(UiText),
    Phrase(Phrase),
    /// Готовая строка отправителя, который фразу ещё не составляет.
    Raw(Arc<str>),
}

impl Wording {
    /// Сами слова и причина отдельно, если она названа.
    pub fn split_reason(&self) -> (&Wording, Option<&Wording>) {
        match self {
            Wording::Phrase(Phrase::Because { text, reason }) => (text, Some(reason)),
            whole => (whole, None),
        }
    }

    /// Эти слова и причина за ними: "настройки не записаны: нет прав".
    pub fn because(self, reason: impl Into<Wording>) -> Self {
        let (text, reason) = (Arc::new(self), Arc::new(reason.into()));

        Phrase::Because { text, reason }.into()
    }
}

impl From<UiText> for Wording {
    fn from(text: UiText) -> Self {
        Wording::Text(text)
    }
}

impl From<Phrase> for Wording {
    fn from(phrase: Phrase) -> Self {
        Wording::Phrase(phrase)
    }
}

impl From<UiText> for Arc<Wording> {
    fn from(text: UiText) -> Self {
        Arc::new(text.into())
    }
}

impl From<Phrase> for Arc<Wording> {
    fn from(phrase: Phrase) -> Self {
        Arc::new(phrase.into())
    }
}

impl Display for Wording {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Wording::Text(text) => f.write_str(t(*text)),
            Wording::Phrase(phrase) => phrase.fmt(f),
            Wording::Raw(text) => f.write_str(text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{UiLanguage, set_language};

    /// Фраза хранит подстановки, а не готовый текст: на новом языке читаются обе её части.
    #[test]
    fn kept_wording_follows_the_language() {
        let wording = Wording::from(Phrase::NotSaved("a.rs".into())).because(UiText::NoPermission);
        assert_eq!(wording.to_string(), "не удалось сохранить a.rs: нет прав");
        set_language(UiLanguage::English);
        assert_eq!(wording.to_string(), "Couldn't save a.rs: permission denied");
        set_language(UiLanguage::Russian);
    }
}
