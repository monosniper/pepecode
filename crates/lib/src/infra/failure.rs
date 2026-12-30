//! Неудача: что сказать о ней человеку и сырой текст, из которого она узнана.

use std::{
    fmt::{self, Display},
    io::{self, ErrorKind},
    sync::Arc,
};

use super::secrets::without_secrets;
use crate::text::{Phrase, UiText, Wording, shown};

/// Почему не вышло. Сырой текст (вывод программы, ошибка системы) лежит отдельно от слов интерфейса
/// и показывается только подробностями.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub text: Wording,
    pub detail: Option<Arc<str>>,
}

impl Failure {
    /// Неудача `text`, о которой система или программа сказала `detail`; пустого не хранит.
    pub fn new(text: impl Into<Wording>, detail: impl Display) -> Self {
        let detail = shown(detail);

        Failure {
            text: text.into(),
            detail: (!detail.trim().is_empty()).then_some(detail),
        }
    }

    /// Та же неудача как причина другой: "настройки не записаны: нет прав". Подробности остаются.
    pub fn of(self, text: impl Into<Wording>) -> Self {
        Failure {
            text: text.into().because(self.text),
            detail: self.detail,
        }
    }

    /// Неудача из нескольких: `text` составляет слова по словам каждой.
    pub fn joined(failures: &[Failure], text: impl FnOnce(Arc<[Wording]>) -> Phrase) -> Self {
        let texts = failures.iter().map(|failure| failure.text.clone());
        let details: Vec<&str> = (failures.iter())
            .filter_map(|failure| failure.detail.as_deref())
            .collect();

        Failure::new(text(texts.collect()), details.join("\n"))
    }

    /// Неудача из всех `failures`, которые перечислены подряд.
    pub fn several(failures: &[Failure]) -> Self {
        match failures {
            [failure] => failure.clone(),
            _ => Failure::joined(failures, Phrase::Several),
        }
    }

    /// Записывает подробности в журнал, если они есть.
    pub fn log_detail(&self) {
        if self.detail.is_some() {
            log!("подробности: {}", without_secrets(&self.full_text()));
        }
    }

    /// Слова для места, где подробностей не показать: они уходят в журнал.
    pub fn into_text(self) -> Wording {
        self.log_detail();

        self.text
    }

    /// Сырой текст, а без него - слова: для места, которое показывает вывод программы.
    pub fn raw_text(&self) -> String {
        let detail = self.detail.as_deref();

        detail.map_or_else(|| self.to_string(), str::to_owned)
    }

    /// Слова и подробности одной строкой: для журнала.
    pub fn full_text(&self) -> String {
        match &self.detail {
            Some(detail) => format!("{self}: {detail}"),
            None => self.to_string(),
        }
    }
}

impl From<Wording> for Failure {
    fn from(text: Wording) -> Self {
        Failure { text, detail: None }
    }
}

impl From<UiText> for Failure {
    fn from(text: UiText) -> Self {
        Wording::from(text).into()
    }
}

impl From<Phrase> for Failure {
    fn from(phrase: Phrase) -> Self {
        Wording::from(phrase).into()
    }
}

/// Частые причины названы словами интерфейса, прочие - ошибка системы. Ошибка, внутри которой уже
/// лежит неудача, ею и становится.
impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        let inner = error.get_ref().and_then(|it| it.downcast_ref::<Failure>());
        if let Some(failure) = inner {
            return failure.clone();
        }
        let text = match error.kind() {
            ErrorKind::NotFound => UiText::PathNotFound,
            ErrorKind::PermissionDenied => UiText::NoPermission,
            ErrorKind::ReadOnlyFilesystem => UiText::DiskIsReadOnly,
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => UiText::NoDiskSpace,
            _ => UiText::SystemError,
        };

        Failure::new(text, error)
    }
}

/// Слова интерфейса без подробностей.
impl Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.text.fmt(f)
    }
}

impl std::error::Error for Failure {}

/// То же, что `into_text`, готовым текстом.
impl From<Failure> for String {
    fn from(failure: Failure) -> Self {
        failure.into_text().to_string()
    }
}

/// Неудача `NotStarted`: программа `program` не запустилась.
pub fn not_started(program: impl Display, error: io::Error) -> Failure {
    Failure::from(error).of(Phrase::NotStarted(shown(program)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_text_stays_out_of_the_words() {
        let error = io::Error::other("Too many open files");
        let failure = Failure::from(error).of(UiText::SettingsNotWritten);
        assert_eq!(failure.to_string(), "настройки не записаны: ошибка системы");
        assert_eq!(failure.detail.as_deref(), Some("Too many open files"));
        assert_eq!(Failure::new(UiText::NotInstalled, " \n").detail, None);
    }

    #[test]
    fn known_reason_is_told_in_words_and_survives_the_system_error() {
        let failure = Failure::from(io::Error::from(ErrorKind::StorageFull));
        assert_eq!(failure.text, UiText::NoDiskSpace.into());
        let wrapped = io::Error::other(failure.clone());
        assert_eq!(Failure::from(wrapped), failure);
    }
}
