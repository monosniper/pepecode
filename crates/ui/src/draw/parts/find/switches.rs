//! Переключатели поиска: учитывать регистр, целое слово, регулярное выражение. Это кнопки-значки с
//! подсказкой, общие для окошка поиска по файлу и окна поиска по проекту.

use crate::{
    draw::{Icon, Scale, buttons::SearchToggle},
    keys::KeyAction,
    text::UiText,
};

/// Сторона кнопки и промежуток между кнопками при масштабе 1.
pub(crate) const SIDE: f32 = 24.0;
pub(crate) const SWITCH_GAP: f32 = 2.0;

/// Переключатели по порядку: значок, название и действие, сочетание которого стоит в подсказке.
pub(crate) const SWITCHES: [(SearchToggle, Icon, UiText, KeyAction); 3] = [
    (
        SearchToggle::Case,
        Icon::MatchCase,
        UiText::MatchCase,
        KeyAction::FindCase,
    ),
    (
        SearchToggle::Word,
        Icon::WholeWord,
        UiText::WholeWord,
        KeyAction::FindWord,
    ),
    (
        SearchToggle::Regex,
        Icon::Regex,
        UiText::RegexSwitch,
        KeyAction::FindRegex,
    ),
];

/// Ширина ряда переключателей.
pub(crate) fn switches_width(scale: Scale) -> f32 {
    let count = SWITCHES.len();

    (count * scale.size(SIDE)) as f32 + (count - 1) as f32 * SWITCH_GAP * scale.ui
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{
        DEFAULT_STYLE, DrawList, Fonts,
        parts::{Painter, find::switch_rects},
    };

    #[test]
    fn row_is_as_wide_as_its_buttons() {
        let fonts = Fonts::new();
        for ui in [1.0, 1.1, 1.25, 1.4, 1.5, 2.0] {
            let mut style = DEFAULT_STYLE.clone();
            style.scale.ui = ui;
            let painter = Painter {
                out: &mut DrawList::default(),
                style: &style,
                fonts: &fonts,
            };
            let [.., (_, last)] = switch_rects(&painter, (0.0, 0, 40));
            let width = switches_width(style.scale);
            assert!((last.right() - width).abs() < 0.01, "{ui}: {width}");
        }
    }
}
