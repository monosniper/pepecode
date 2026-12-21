//! Общее поведение: код один, значение - у владельца.

pub mod field;
pub mod list;
pub mod scroll;
pub mod scrollbar;
pub mod zoom;

use pepe_ui::{
    draw::{Display, Fonts, Look, pen::Pen},
    keys::Act,
};

/// Мерка без рисунка.
pub fn with_measuring_pen<R>(look: &Look, fonts: &Fonts, using: impl FnOnce(&Pen) -> R) -> R {
    let out = &mut Display::default();

    using(&Pen { out, look, fonts })
}

/// Действия `parts` одним списком из `N`: область берёт действия поля или списка и свои.
pub const fn concat_actions<const N: usize>(parts: &[&[Act]]) -> [Act; N] {
    let mut all = [Act::ALL[0]; N];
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
