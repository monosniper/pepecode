//! Проекты в каталоге состояния: недавние и имя файла сеанса.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use crate::infra::util::{MAX_STATE_FILE_SIZE, read_regular};

/// Файл со списком недавних проектов в каталоге состояния `state`: по пути в строке,
/// последний открытый первым.
pub fn recent_file(state: &Path) -> PathBuf {
    state.join("recent")
}

/// Проект из каталога состояния `state`, открытый последним, если его каталог ещё на месте. Читает диск: вызывается
/// при запуске, до создания окна.
pub fn last(state: Option<&Path>) -> Option<PathBuf> {
    recent(state)
        .into_iter()
        .next()
        .filter(|root| root.is_dir())
}

/// Недавние проекты из каталога состояния `state`.
pub fn recent(state: Option<&Path>) -> Vec<PathBuf> {
    let listed =
        state.and_then(|state| read_regular(&recent_file(state), MAX_STATE_FILE_SIZE).ok());

    parse(&listed.unwrap_or_default())
}

pub fn parse(listed: &[u8]) -> Vec<PathBuf> {
    let lines = listed.split(|&byte| byte == b'\n');

    lines
        .filter(|line| !line.is_empty())
        .map(|line| crate::platform::os_str(line).into())
        .collect()
}

/// Имя файла сеанса проекта `root`: путь с `%` вместо `/`. Длинное имя укорачивается и
/// дополняется хешем пути: имя файла не длиннее 255 байт.
pub fn session_name(root: &Path) -> OsString {
    let bytes: Vec<u8> = (crate::platform::bytes(root.as_os_str()).iter())
        .map(|&byte| if byte == b'/' { b'%' } else { byte })
        .collect();
    if bytes.len() <= 200 {
        return crate::platform::os_string(bytes);
    }
    let hash = crate::infra::dirs::stable_hash(crate::platform::bytes(root.as_os_str()));
    let mut name = bytes[bytes.len() - 180..].to_vec();
    name.extend(format!("-{hash:016x}").into_bytes());

    crate::platform::os_string(name)
}

/// Сколько недавних проектов помнит редактор.
pub const RECENT: usize = 20;

/// Список недавних проектов без `root`.
pub fn without(root: &Path, listed: &[u8]) -> Vec<u8> {
    let mut kept = Vec::new();
    for path in parse(listed).into_iter().filter(|path| path != root) {
        kept.extend(crate::platform::bytes(path.as_os_str()));
        kept.push(b'\n');
    }

    kept
}

/// Список недавних проектов с `root` на первом месте, не длиннее `RECENT`. Путь с переводом
/// строки в список не попадает: он разбил бы его.
pub fn promote(root: &Path, listed: &[u8]) -> Vec<u8> {
    let root = crate::platform::bytes(root.as_os_str());
    if root.contains(&b'\n') {
        return listed.to_vec();
    }
    let rest = parse(listed)
        .into_iter()
        .filter(|path| crate::platform::bytes(path.as_os_str()) != root);
    let mut promoted = root.to_vec();
    for path in rest.take(RECENT - 1) {
        promoted.push(b'\n');
        promoted.extend(crate::platform::bytes(path.as_os_str()));
    }
    promoted.push(b'\n');

    promoted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_name_keeps_short_paths_and_hashes_long_ones() {
        assert_eq!(session_name(Path::new("/home/a/p")), "%home%a%p");
        let deep = PathBuf::from(format!("/{}", "каталог/".repeat(40)));
        let name = session_name(&deep);
        assert!(name.len() <= 255, "{}", name.len());
        assert_ne!(name, session_name(&deep.join("x")));
    }

    #[test]
    fn opened_project_moves_to_the_top_of_the_recent_list() {
        let listed = promote(Path::new("/a"), b"");
        assert_eq!(listed, b"/a\n");
        let listed = promote(Path::new("/b"), &listed);
        assert_eq!(listed, b"/b\n/a\n");
        assert_eq!(promote(Path::new("/a"), &listed), b"/a\n/b\n");
        assert_eq!(parse(&listed), [Path::new("/b"), Path::new("/a")]);
        // Путь с переводом строки не запоминается.
        assert_eq!(promote(Path::new("/c\nd"), &listed), listed);

        let mut listed = Vec::new();
        for index in 0..RECENT + 5 {
            listed = promote(Path::new(&format!("/p{index}")), &listed);
        }
        let recent = parse(&listed);
        assert_eq!(recent.len(), RECENT);
        assert_eq!(recent[0], Path::new(&format!("/p{}", RECENT + 4)));
    }
}
