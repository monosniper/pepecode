//! Язык системы по переменным окружения.

use std::ffi::OsString;

use crate::text::UiLanguage;

/// Переменные локали сообщений: первая непустая главнее остальных.
const VARIABLES: [&str; 3] = ["LC_ALL", "LC_MESSAGES", "LANG"];

pub fn ui_language() -> UiLanguage {
    language_of(|name| std::env::var_os(name))
}

fn language_of(variable: impl Fn(&str) -> Option<OsString>) -> UiLanguage {
    let locale = (VARIABLES.iter())
        .filter_map(|name| variable(name))
        .find(|locale| !locale.is_empty());

    UiLanguage::of_locale(&locale.unwrap_or_default().to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_set_variable_decides() {
        let of = |variables: &[(&str, &str)]| {
            language_of(|name| {
                let value = variables.iter().find(|(variable, _)| *variable == name);

                value.map(|(_, value)| value.into())
            })
        };
        assert_eq!(of(&[("LANG", "ru_RU.UTF-8")]), UiLanguage::Russian);
        assert_eq!(of(&[("LANG", "de_DE.UTF-8")]), UiLanguage::English);
        // Русинский - другой язык.
        assert_eq!(of(&[("LANG", "rue_UA.UTF-8")]), UiLanguage::English);
        for locale in ["ru", "ru.UTF-8", "ru@euro", "ru_UA"] {
            assert_eq!(of(&[("LANG", locale)]), UiLanguage::Russian, "{locale}");
        }
        assert_eq!(of(&[]), UiLanguage::English);
        let messages = ("LC_MESSAGES", "en_US.UTF-8");
        assert_eq!(of(&[("LANG", "ru"), messages]), UiLanguage::English);
        let all = [("LC_ALL", "ru_RU"), messages, ("LANG", "C")];
        assert_eq!(of(&all), UiLanguage::Russian);
        let empty = [("LC_ALL", ""), ("LANG", "ru_RU.UTF-8")];
        assert_eq!(of(&empty), UiLanguage::Russian);
    }
}
