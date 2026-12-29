//! Язык интерфейса: какой действует и какой выбран в настройках. Действующий один на процесс, потому
//! что тексты нужны и фоновым потокам. В тестах (возможность `local-language`) он свой у каждого потока и
//! сначала русский.

use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiLanguage {
    Russian,
    English,
}

impl UiLanguage {
    /// Язык локали `locale`, например `ru_RU.UTF-8`.
    pub fn of_locale(locale: &str) -> Self {
        match locale.split(['_', '.', '@']).next() {
            Some("ru") => UiLanguage::Russian,
            _ => UiLanguage::English,
        }
    }

    /// Название языка на нём самом.
    pub const fn name(self) -> &'static str {
        match self {
            UiLanguage::Russian => "Русский",
            UiLanguage::English => "English",
        }
    }
}

/// Язык из настроек.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LanguageChoice {
    #[default]
    System,
    Fixed(UiLanguage),
}

impl LanguageChoice {
    /// Варианты по порядку показа.
    pub const ALL: [LanguageChoice; 3] = [
        LanguageChoice::System,
        LanguageChoice::Fixed(UiLanguage::Russian),
        LanguageChoice::Fixed(UiLanguage::English),
    ];

    /// Значение в файле настроек.
    pub const fn id(self) -> &'static str {
        match self {
            LanguageChoice::System => "system",
            LanguageChoice::Fixed(UiLanguage::Russian) => "ru",
            LanguageChoice::Fixed(UiLanguage::English) => "en",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.id() == id)
    }

    /// Выбранный язык, если язык системы - `system`.
    pub fn resolve(self, system: UiLanguage) -> UiLanguage {
        match self {
            LanguageChoice::System => system,
            LanguageChoice::Fixed(language) => language,
        }
    }
}

#[cfg(not(any(test, feature = "local-language")))]
fn with<R>(work: impl FnOnce(&AtomicBool) -> R) -> R {
    static IS_ENGLISH: AtomicBool = AtomicBool::new(false);

    work(&IS_ENGLISH)
}

#[cfg(any(test, feature = "local-language"))]
fn with<R>(work: impl FnOnce(&AtomicBool) -> R) -> R {
    thread_local! {
        static IS_ENGLISH: AtomicBool = const { AtomicBool::new(false) };
    }

    IS_ENGLISH.with(work)
}

/// Действующий язык.
pub fn language() -> UiLanguage {
    match with(|is_english| is_english.load(Ordering::Relaxed)) {
        true => UiLanguage::English,
        false => UiLanguage::Russian,
    }
}

/// Делает язык `language` действующим; возвращает, был ли до этого другой.
pub fn set_language(language: UiLanguage) -> bool {
    let is_english = language == UiLanguage::English;

    with(|current| current.swap(is_english, Ordering::Relaxed)) != is_english
}
