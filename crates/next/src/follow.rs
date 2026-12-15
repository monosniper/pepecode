//! Своё вслед за чужим: места в тексте - за правками, пути - за переездом.

use std::path::{Path, PathBuf};

use pepe_core::Change;

/// Путь `path` после переезда `old` в `new`; `None` - он не под `old`.
pub fn moved_path(path: &Path, old: &Path, new: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(old).ok()?;

    // У самого `old` остатка нет, а `join` пустого дописал бы черту.
    Some(match rest.as_os_str().is_empty() {
        true => new.to_owned(),
        false => new.join(rest),
    })
}

/// Строка `line` после правок `moves`; `None` - начало строки заменено.
pub fn moved_line(line: usize, moves: &[Change]) -> Option<usize> {
    moves.iter().try_fold(line, |line, change| {
        let (start, old_end, new_end) = (change.start, change.old_end, change.new_end);
        if line < start.line || (line == start.line && start.chars > 0) {
            Some(line)
        } else if line > old_end.line {
            Some(line - old_end.line + new_end.line)
        } else {
            (line == old_end.line).then_some(new_end.line)
        }
    })
}

/// Место (строка, символ) после правок `moves`; `None` - место было внутри заменённого.
pub fn moved(at: (usize, usize), moves: &[Change]) -> Option<(usize, usize)> {
    moves.iter().try_fold(at, |(line, column), change| {
        let (start, old_end, new_end) = (change.start, change.old_end, change.new_end);
        if (line, column) < (start.line, start.chars) {
            Some((line, column))
        } else if (line, column) < (old_end.line, old_end.chars) {
            None
        } else if line == old_end.line {
            Some((new_end.line, column - old_end.chars + new_end.chars))
        } else {
            Some((line - old_end.line + new_end.line, column))
        }
    })
}
