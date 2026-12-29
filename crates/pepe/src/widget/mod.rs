//! Общие части интерфейса: поле ввода, внутреннее окно, список, список языков, прокрутка, масштаб. Код здесь, а значение хранит
//! компонент-владелец.

pub mod field;
pub mod floating;
pub mod language_list;
pub mod list;
pub mod scroll;
pub mod scrollbar;
pub mod text_box;
pub mod zoom;

use pepe_ui::{
    draw::{self, DrawList, Fonts, UiStyle, parts::Painter},
    keys::KeyAction,
};

use crate::exec::view::Rect;

/// Даёт `measure` рисовальщик для измерений: нарисованное им выбрасывается.
pub fn with_measuring_pen<R>(
    style: &UiStyle,
    fonts: &Fonts,
    measure: impl FnOnce(&Painter) -> R,
) -> R {
    let out = &mut DrawList::default();

    measure(&Painter { out, style, fonts })
}

/// Собирает действия из `parts` в один список длиной `N`, чтобы область брала и свои действия, и
/// действия поля или списка.
pub const fn concat_actions<const N: usize>(parts: &[&[KeyAction]]) -> [KeyAction; N] {
    let mut actions = [KeyAction::ALL[0]; N];
    let (mut part_index, mut count) = (0, 0);
    while part_index < parts.len() {
        let mut action_index = 0;
        while action_index < parts[part_index].len() {
            actions[count] = parts[part_index][action_index];
            (action_index, count) = (action_index + 1, count + 1);
        }
        part_index += 1;
    }
    assert!(count == N, "N - длина частей вместе");

    actions
}

/// Место `rect` области `area` в координатах окна.
pub(crate) fn to_window_rect(area: Rect, rect: draw::Rect) -> Rect {
    Rect::new(
        area.x + f64::from(rect.left),
        area.y + f64::from(rect.top),
        rect.width.into(),
        rect.height as f64,
    )
}
