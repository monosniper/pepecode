//! Каким проектам разрешено запускать свои программы форматирования: файл каталога состояния, общий
//! для всех окон.

use std::path::Path;

use crate::system::System;

/// В файле по строке на проект: слово и путь, последнее решение первым.
const FILE: &str = "project-formatters";
const ALLOWED: &str = "allow";
const REFUSED: &str = "refuse";
/// Столько последних решений помнится.
const MAX_DECISIONS: usize = 200;

/// Решение о проекте `directory`; `None` - его ещё не спрашивали.
pub(super) fn stored(system: &dyn System, directory: &Path) -> Option<bool> {
    let content = system.read_state(Path::new(FILE)).ok()??;
    let content = String::from_utf8_lossy(&content);

    content.lines().find_map(|line| {
        let (word, path) = line.split_once(' ')?;
        let is_same = Path::new(path) == directory;

        match word {
            ALLOWED if is_same => Some(true),
            REFUSED if is_same => Some(false),
            _ => None,
        }
    })
}

/// Запоминает решение о проекте `directory`. Путь, который в строку файла не записать, не
/// запоминается: о таком проекте спросят снова.
pub(super) fn store(system: &dyn System, directory: &Path, is_allowed: bool) {
    let Some(path) = directory.to_str().filter(|path| !path.contains('\n')) else {
        return;
    };
    let word = if is_allowed { ALLOWED } else { REFUSED };
    system.update_state(Path::new(FILE), &|content| {
        let content = String::from_utf8_lossy(content);
        let others = content
            .lines()
            .filter(|line| line.split_once(' ').is_some_and(|(_, other)| other != path));
        let mut lines = format!("{word} {path}\n");
        for line in others.take(MAX_DECISIONS - 1) {
            lines.push_str(line);
            lines.push('\n');
        }

        lines.into_bytes()
    });
}
