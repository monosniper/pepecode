//! Строки списка мест: имя файла и путь.

use std::path::{Path, PathBuf};

use pepe_core::Cursor;

use crate::chrome::popup::msg::Item;
pub(super) use pepe_lib::nav::places::read_lines;

/// Строки списка мест: имя файла и путь файла от корня `root` с номером строки.
pub(super) fn place_rows(places: &[(PathBuf, Cursor)], root: &Path) -> Vec<Item> {
    (places.iter())
        .map(|(file, place)| {
            let name = crate::infra::util::name(file);
            let path = crate::infra::util::relative(file, root)
                .display()
                .to_string();
            let sub = format!("{path}:{}", place.line + 1);
            Item {
                text: name,
                sub,
                place: Some((file.clone(), place.line)),
                ..Item::default()
            }
        })
        .collect()
}
