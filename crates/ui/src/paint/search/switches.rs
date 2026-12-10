//! Переключатели поиска - кнопки-значки с подсказкой: учитывать регистр, целое слово,
//! регулярное выражение; одни на окошко поиска по файлу и окно поиска по проекту.

use crate::paint::{
    Painter, Rect,
    kit::{Canvas, Ghost, Icon, Role, SearchToggle, Target, Tip},
    size,
};
use crate::text::{Text, t};

/// Сторона кнопки и промежуток между кнопками при масштабе 1.
const SIDE: f32 = 24.0;
const GAP: f32 = 2.0;

/// Переключатели по порядку: значок, название и клавиша подсказки.
const SWITCHES: [(SearchToggle, Icon, Text, &str); 3] = [
    (
        SearchToggle::Case,
        Icon::MatchCase,
        Text::MatchCase,
        "Alt+C",
    ),
    (
        SearchToggle::Word,
        Icon::WholeWord,
        Text::WholeWord,
        "Alt+W",
    ),
    (SearchToggle::Regex, Icon::Regex, Text::RegexSwitch, "Alt+R"),
];

/// Ширина ряда переключателей.
pub(super) fn switches_width(scale: f32) -> f32 {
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
        for (&(switch, sign, name, key), on) in SWITCHES.iter().zip(on) {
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
            self.tip(target, Tip::Button { name: t(name), key });
            left += side as f32 + GAP * scale;
        }
    }
}
