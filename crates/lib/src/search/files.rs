//! Файлы проекта обходом каталогов.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// Каталоги, в которые не заходит обход проекта без git.
const SKIPPED: [&str; 3] = ["target", "node_modules", "vendor"];

/// Больше стольких файлов обход проекта без git не собирает.
pub const WALKED: usize = 200_000;

/// Собирает файлы каталога `dir` (путь от корня `root`) и его подкаталогов, кроме скрытых
/// и каталогов из `SKIPPED`, но не больше `WALKED`; `stale` - обход больше не нужен.
pub fn walk(root: &Path, dir: &Path, files: &mut Vec<PathBuf>, stale: &dyn Fn() -> bool) {
    let Ok(entries) = fs::read_dir(root.join(dir)) else {
        return;
    };
    for entry in entries.flatten() {
        if files.len() >= WALKED || stale() {
            return;
        }
        let name = entry.file_name();
        let known = name
            .to_str()
            .is_some_and(|name| !name.starts_with('.') && !SKIPPED.contains(&name));
        match entry.file_type() {
            Ok(kind) if kind.is_dir() && known => walk(root, &dir.join(name), files, stale),
            Ok(kind) if kind.is_file() => files.push(dir.join(name)),
            _ => {}
        }
    }
}
