//! Строки разделов настроек с нынешними значениями: темы и стили карточками, языки и их
//! серверы, подключения.

use crate::text::{Text, t};
use crate::{
    paint::{self},
    theme::{self, Theme},
};

/// Путь к файлу кода проверки в её команде: первое слово с расширением скрипта.
pub(crate) fn script(command: &str) -> Option<String> {
    let scripts = [".php", ".sh", ".py", ".rb", ".js", ".pl"];

    command
        .split_whitespace()
        .find(|word| scripts.iter().any(|extension| word.ends_with(extension)))
        .map(str::to_owned)
}

/// Карточки стилей подсветки поверх темы `base`: фон темы и образец кода цветами стиля.
pub(crate) fn style_cards(base: Theme) -> Vec<paint::Card> {
    let cards = theme::STYLES.iter().map(|(name, style)| {
        let styled = base.styled(style);
        let color = |scope| {
            crate::lang::syntax::Class::of(scope)
                .map_or(styled.text, |class| styled.syntax[class.index()])
        };
        let (keyword, function, punct, variable, comment, string) = (
            color("keyword"),
            color("function"),
            color("punctuation"),
            color("variable"),
            color("comment"),
            color("string"),
        );
        let sample = vec![
            vec![
                ("public ", keyword),
                ("function ", keyword),
                ("logout", function),
                ("(", punct),
                ("$s", variable),
                (")", punct),
            ],
            vec![("{", punct)],
            vec![(t(Text::SampleComment), comment)],
            vec![
                ("    $ttl", variable),
                (" = ", punct),
                ("config", function),
                ("(", punct),
                ("'session'", string),
                (");", punct),
            ],
            vec![("}", punct)],
        ];
        let note = match *name {
            "theme" => "PepeCode",
            "idea" => "IDEA",
            _ => "Helix",
        };

        paint::Card {
            name: theme::label(style).to_owned(),
            note: note.to_owned(),
            background: base.background,
            chrome: base.chrome,
            text: base.text,
            sample,
            code: true,
        }
    });

    cards.collect()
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
