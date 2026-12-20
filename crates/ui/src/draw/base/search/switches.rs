//! Переключатели поиска - кнопки-значки с подсказкой: учитывать регистр, целое слово,
//! регулярное выражение; одни на окошко поиска по файлу и окно поиска по проекту.

use crate::draw::base::{
    Painter, Rect,
    kit::{Canvas, Ghost, Icon, Role, SearchToggle, Target, Tip},
    size,
};
use crate::keys::Act;
use crate::text::{Text, t};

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

impl Painter {
    /// Рисует переключатели от левого края `left` посередине полосы с верхом `top` и высотой
    /// `height` на поверхности `surface`; `on` - включены ли регистр, слово и выражение.
    /// В карте попаданий: `Target::Switch` (`Toggle`) с подсказкой.
    pub(super) fn switches(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (left, top, height): (f32, i32, usize),
        (surface, on): (u32, [bool; 3]),
    ) {
        let side = size(SIDE, scale);
        let top = top + (height as i32 - side as i32) / 2;
        let mut left = left;
        for (&(switch, sign, name, act), on) in SWITCHES.iter().zip(on) {
            let target = Target::Switch(switch);
            let ghost = Ghost {
                rect: Rect {
                    left,
                    top,
                    width: side as f32,
                    height: side,
                },
                radius: 4.0,
                surface,
                target,
                role: Role::Toggle,
                disabled: false,
            };
            self.icon_button(canvas, scale, (sign, self.theme.dim), ghost, on);
            let act = Some(act);
            self.tip(target, Tip::Button { name: t(name), act });
            left += side as f32 + GAP * scale;
        }
    }
}
