//! Карточки тем и стилей подсветки экрана настроек: имя, пояснение и образец кода цветами.

use super::Card;
use crate::{
    syntax::Class,
    text::{Text, t},
    theme::{self, Theme},
};

/// Подписи тем на карточках: имя и пояснение, по порядку `theme::NAMES`.
const THEMES: [(&str, &str); 5] = [
    (t(Text::ThemeGraphite), t(Text::ThemeDark)),
    (t(Text::ThemePaper), t(Text::ThemeLight)),
    (t(Text::ThemeMidnight), t(Text::ThemeForOled)),
    (t(Text::ThemeSand), t(Text::ThemeWarm)),
    (t(Text::ThemeForest), t(Text::ThemeDarkGreen)),
];

/// Карточки тем: имя, пояснение и образец кода в цветах темы.
pub fn theme_cards() -> Vec<Card> {
    theme::NAMES
        .iter()
        .zip(THEMES)
        .filter_map(|(name, (title, kind))| {
            let theme = Theme::named(name)?;
            let color = |class: Class| theme.syntax[class.index()];

            Some(Card {
                name: title.to_owned(),
                note: kind.to_owned(),
                background: theme.background,
                chrome: theme.chrome,
                text: theme.text,
                sample: vec![
                    vec![
                        ("public", color(Class::Keyword)),
                        ("function", color(Class::Keyword)),
                        ("logout", color(Class::Function)),
                    ],
                    vec![
                        ("$ttl", theme.text),
                        ("=", theme.dim),
                        ("config", color(Class::Function)),
                    ],
                    vec![
                        ("// TTL", color(Class::Comment)),
                        (t(Text::SampleFrom), color(Class::Comment)),
                    ],
                    vec![
                        ("return", color(Class::Keyword)),
                        ("'ok'", color(Class::String)),
                    ],
                ],
                code: false,
            })
        })
        .collect()
}

/// Карточки стилей подсветки поверх темы `base`: фон темы и образец кода цветами стиля.
pub fn style_cards(base: Theme) -> Vec<Card> {
    let cards = theme::STYLES.iter().map(|(name, style)| {
        let styled = base.styled(style);
        let color =
            |scope| Class::of(scope).map_or(styled.text, |class| styled.syntax[class.index()]);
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

        Card {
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
