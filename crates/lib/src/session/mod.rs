//! Что редактор хранит между запусками: состояния показа файлов, недавние проекты и файлы
//! аварийного сохранения.

use std::path::{Path, PathBuf};

use crate::platform;

pub mod file_view_states;
pub mod projects;
pub mod rescue_files;
pub mod reviews;

/// Путь, каким он стоит в строке файла состояния: байтами, а перевод строки заменён нулевым байтом.
/// Нулевого байта в путях не бывает, поэтому всё прочее, и `\` тоже, записано как есть.
pub fn path_bytes(path: &Path) -> Vec<u8> {
    swapped(platform::bytes(path.as_os_str()), b'\n', 0)
}

/// Путь, записанный `path_bytes`; `None` - на этой системе такого не бывает.
pub fn path_of(bytes: &[u8]) -> Option<PathBuf> {
    platform::os_str(&swapped(bytes, 0, b'\n')).map(PathBuf::from)
}

fn swapped(bytes: &[u8], from: u8, to: u8) -> Vec<u8> {
    let bytes = bytes.iter();

    bytes
        .map(|&byte| if byte == from { to } else { byte })
        .collect()
}
