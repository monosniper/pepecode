//! Общее поведение: код один, значение - у владельца.

pub mod bar;
pub mod field;
pub mod list;
pub mod scroll;
pub mod zoom;

use pepe_ui::keys::Act;

/// Действия `parts` одним списком из `N`: область берёт действия поля или списка и свои.
pub const fn joined<const N: usize>(parts: &[&[Act]]) -> [Act; N] {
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
