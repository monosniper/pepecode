//! Каким проектам разрешено запускать свои программы форматирования: файл каталога состояния, общий
//! для всех окон.

use std::path::Path;

use pepe_lib::session::path_bytes;

use crate::system::System;

/// В файле по строке на проект: слово и путь, последнее решение первым.
const FILE: &str = "project-formatters";
const ALLOWED: &str = "allow";
const REFUSED: &str = "refuse";
/// Столько последних решений помнится.
const MAX_DECISIONS: usize = 200;

/// Решения по порядку: слово и записанный путь.
fn decisions(content: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let lines = content.split(|&byte| byte == b'\n');

    lines.filter_map(|line| {
        let space = line.iter().position(|&byte| byte == b' ')?;

        Some((&line[..space], &line[space + 1..]))
    })
}

/// Решение о проекте `directory`; `None` - его ещё не спрашивали.
pub(super) fn stored(system: &dyn System, directory: &Path) -> Option<bool> {
    let content = system.read_state(Path::new(FILE)).ok()??;
    let directory = path_bytes(directory);
    let mut own = decisions(&content).filter(|(_, path)| *path == directory);

    own.find_map(|(word, _)| match std::str::from_utf8(word).ok()? {
        ALLOWED => Some(true),
        REFUSED => Some(false),
        _ => None,
    })
}

/// Запоминает решение о проекте `directory`.
pub(super) fn store(system: &dyn System, directory: &Path, is_allowed: bool) {
    let path = &*path_bytes(directory);
    let word = if is_allowed { ALLOWED } else { REFUSED };
    system.update_state(Path::new(FILE), &|content| {
        let others = decisions(content).filter(|(_, other)| *other != path);
        let lines = [(word.as_bytes(), path)].into_iter().chain(others);

        (lines.take(MAX_DECISIONS))
            .flat_map(|(word, path)| [word, b" ", path, b"\n"].concat())
            .collect()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenarios::harness::Harness;

    /// Решение помнится за точным путём: у проекта с `\r` или переводом строки в имени оно своё.
    #[test]
    fn permission_belongs_to_the_exact_directory() {
        let h = Harness::new(&[], false);
        let system = &*h.system;
        let directories = ["/a", "/a\r", "/a\nb", r"/a\nb"].map(Path::new);
        for (index, directory) in directories.into_iter().enumerate() {
            assert_eq!(stored(system, directory), None, "{directory:?}");
            store(system, directory, index % 2 == 0);
        }
        let decisions = directories.map(|directory| stored(system, directory));
        assert_eq!(
            decisions,
            [Some(true), Some(false), Some(true), Some(false)]
        );
    }
}
