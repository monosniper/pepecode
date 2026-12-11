//! Сообщения `Session`, прочитанный сеанс и строки текста сеанса, которые пишут владельцы его
//! частей.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use pepe_core::Cursor;

pub(crate) use super::welcome::Project;
use crate::editor::texts::msg::Placement;

/// Прочитанный сеанс проекта `root`.
#[derive(Debug)]
pub(crate) struct Resume {
    pub(crate) root: PathBuf,
    /// Раскрытые каталоги.
    pub(crate) dirs: Vec<PathBuf>,
    /// Вкладки левой (при одной панели - единственной) и правой панели.
    pub(crate) tabs: Vec<PathBuf>,
    pub(crate) sides: Vec<PathBuf>,
    /// Показанная вкладка и показанная в другой панели.
    pub(crate) shown: Option<PathBuf>,
    pub(crate) other: Option<PathBuf>,
    /// Доля левой панели.
    pub(crate) share: Option<f32>,
    /// Панель файлов спрятана в полоску.
    pub(crate) hidden: bool,
    /// Кодировки вкладок.
    pub(crate) encodings: HashMap<PathBuf, pepe_core::Encoding>,
    /// Перенос строк вкладок, у которых его переключали.
    pub(crate) wraps: Vec<(PathBuf, bool)>,
    /// Места вкладок и закрытых файлов, давние - первыми.
    pub(crate) places: Vec<(PathBuf, Placement)>,
}

/// Строка сеанса `<kind> <путь>`; путь пишется байтами, путь с переводом строки разбил бы файл
/// и не пишется.
pub(crate) fn entry(kind: &str, path: &Path) -> Vec<u8> {
    let bytes = crate::platform::bytes(path.as_os_str());
    let mut line = Vec::new();
    if !bytes.contains(&b'\n') {
        line.extend(kind.as_bytes());
        line.push(b' ');
        line.extend(bytes);
        line.push(b'\n');
    }

    line
}

/// Строка места `placement` файла `path`: `place <место> <путь>`.
pub(crate) fn place_entry(path: &Path, placement: &Placement) -> Vec<u8> {
    entry(&format!("place {}", word(placement)), path)
}

/// Место одним словом: `курсоры;верх;доля;сдвиг;свёртки`, курсор - `строка.колонка`, пара -
/// через `-`, списки - через `,`.
fn word(placement: &Placement) -> String {
    let at = |cursor: Cursor| format!("{}.{}", cursor.line, cursor.column);
    let carets: Vec<String> = (placement.carets.iter())
        .map(|&(anchor, cursor)| format!("{}-{}", at(anchor), at(cursor)))
        .collect();
    let folds: Vec<String> = (placement.folds.iter())
        .map(|(head, last)| format!("{head}-{last}"))
        .collect();
    let (top, part) = placement.top;

    format!(
        "{};{};{part};{};{}",
        carets.join(","),
        at(top),
        placement.left,
        folds.join(",")
    )
}
