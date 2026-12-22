//! Переключатели поиска: учитывать регистр, целое слово, регулярное выражение. Это кнопки-значки с
//! подсказкой, общие для окошка поиска по файлу и окна поиска по проекту.

use crate::{
    draw::{Icon, buttons::SearchToggle},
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
pub(crate) fn switches_width(scale: f32) -> f32 {
    (3.0 * SIDE + 2.0 * SWITCH_GAP) * scale
}
