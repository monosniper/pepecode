//! Переключатели поиска - кнопки-значки с подсказкой: учитывать регистр, целое слово,
//! регулярное выражение; одни на окошко поиска по файлу и окно поиска по проекту.

use crate::draw::base::kit::{Icon, SearchToggle};
use crate::keys::Act;
use crate::text::Text;

/// Сторона кнопки и промежуток между кнопками при масштабе 1.
pub(crate) const SIDE: f32 = 24.0;
pub(crate) const GAP: f32 = 2.0;

/// Переключатели по порядку: значок, название и клавиша подсказки.
pub(crate) const SWITCHES: [(SearchToggle, Icon, Text, Act); 3] = [
    (
        SearchToggle::Case,
        Icon::MatchCase,
        Text::MatchCase,
        Act::FindCase,
    ),
    (
        SearchToggle::Word,
        Icon::WholeWord,
        Text::WholeWord,
        Act::FindWord,
    ),
    (
        SearchToggle::Regex,
        Icon::Regex,
        Text::RegexSwitch,
        Act::FindRegex,
    ),
];

/// Ширина ряда переключателей.
pub(crate) fn switches_width(scale: f32) -> f32 {
    (3.0 * SIDE + 2.0 * GAP) * scale
}
