//! Общее поведение: код один, значение - у владельца.

pub mod field;
pub mod list;
pub mod scroll;
pub mod scrollbar;
pub mod zoom;

use pepe_ui::{
    draw::{DrawList, Fonts, UiStyle, parts::Painter},
    keys::KeyAction,
};

/// Измерение без рисунка.
pub fn with_measuring_pen<R>(
    style: &UiStyle,
    fonts: &Fonts,
    using: impl FnOnce(&Painter) -> R,
) -> R {
    let out = &mut DrawList::default();

    using(&Painter { out, style, fonts })
}

/// Действия `parts` одним списком из `N`: область берёт действия поля или списка и свои.
pub const fn concat_actions<const N: usize>(parts: &[&[KeyAction]]) -> [KeyAction; N] {
    let mut all = [KeyAction::ALL[0]; N];
    let (mut part, mut count) = (0, 0);
    while part < parts.len() {
        let mut at = 0;
        while at < parts[part].len() {
            all[count] = parts[part][at];
            (at, count) = (at + 1, count + 1);
        }
        part += 1;
    }
    assert!(count == N, "N - длина частей вместе");

    all
}
