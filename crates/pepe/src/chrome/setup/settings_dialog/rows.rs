//! Строки разделов настроек с нынешними значениями: темы и стили карточками, языки и их
//! серверы, подключения.

use crate::theme::Theme;
use pepe_ui::paint::style_cards;

/// Путь к файлу кода проверки в её команде: первое слово с расширением скрипта.
pub(crate) fn script(command: &str) -> Option<String> {
    let scripts = [".php", ".sh", ".py", ".rb", ".js", ".pl"];

    command
        .split_whitespace()
        .find(|word| scripts.iter().any(|extension| word.ends_with(extension)))
        .map(str::to_owned)
}

impl crate::chrome::setup::Setup {
    /// Стили подсветки для экрана настроек: карточка - фон темы и образец кода цветами стиля.
    /// Собираются на смену темы, а не на каждый кадр экрана.
    pub(crate) fn card_styles(&mut self, now: &pepe_lib::config::settings::Settings) {
        if (self.dialog.style_cards.as_ref()).is_none_or(|(theme, _)| *theme != now.theme_name) {
            let cards = style_cards(Theme::named(&now.theme_name).unwrap_or(now.theme));
            self.dialog.style_cards = Some((now.theme_name.clone(), cards));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_is_the_first_word_with_a_script_extension() {
        assert_eq!(
            script("php tools/check.php --all"),
            Some("tools/check.php".into())
        );
        assert_eq!(script("./lint.sh"), Some("./lint.sh".into()));
        assert_eq!(script("phpcs --standard=x"), None);
    }
}
