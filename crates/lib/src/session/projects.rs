//! Список недавних проектов в каталоге состояния и имя файла сеанса проекта.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use crate::infra::util::{MAX_STATE_FILE_SIZE, read_regular};

/// Файл со списком недавних проектов в каталоге состояния `state`: на каждой строке путь,
/// открытый последним стоит первым.
pub fn recent_file(state: &Path) -> PathBuf {
    state.join("recent")
}

/// Проект из каталога состояния `state`, открытый последним, если его каталог ещё на месте. Читает
/// диск: вызывается при запуске, до создания окна.
pub fn last(state: Option<&Path>) -> Option<PathBuf> {
    recent(state)
        .into_iter()
        .next()
        .filter(|root| root.is_dir())
}

/// Недавние проекты из каталога состояния `state`.
pub fn recent(state: Option<&Path>) -> Vec<PathBuf> {
    let recent_list = state.and_then(|state| {
        read_regular(&recent_file(state), MAX_STATE_FILE_SIZE)
            .inspect_err(|error| {
                if error.kind() != std::io::ErrorKind::NotFound {
                    log!("недавние проекты не прочитаны: {error}");
                }
            })
            .ok()
    });

    parse(&recent_list.unwrap_or_default())
}

pub fn parse(recent_list: &[u8]) -> Vec<PathBuf> {
    let lines = recent_list.split(|&byte| byte == b'\n');

    lines
        .filter(|line| !line.is_empty())
        .filter_map(crate::platform::os_str)
        .map(PathBuf::from)
        .collect()
}

/// Имя файла сеанса проекта `root`: путь с `%` вместо `/`. Имя файла не может быть длиннее 255
/// байт, поэтому от длинного пути остаётся конец, к которому дописан хеш всего пути. Хеш есть и у
/// пути, в котором свой `%`: без него `/a%b` и `/a/b` дали бы одно имя.
pub fn session_name(root: &Path) -> OsString {
    let bytes: Vec<u8> = (crate::platform::bytes(root.as_os_str()).iter())
        .map(|&byte| if byte == b'/' { b'%' } else { byte })
        .collect();
    let has_percent = crate::platform::bytes(root.as_os_str()).contains(&b'%');
    if bytes.len() <= 200 && !has_percent {
        return crate::platform::os_string(bytes);
    }
    let hash = crate::infra::dirs::stable_hash(crate::platform::bytes(root.as_os_str()));
    let mut name = bytes[bytes.len().saturating_sub(180)..].to_vec();
    name.extend(format!("-{hash:016x}").into_bytes());

    crate::platform::os_string(name)
}

/// Сколько недавних проектов помнит редактор.
pub const MAX_RECENT_PROJECTS: usize = 20;

/// Список недавних проектов без `root`.
pub fn without(root: &Path, recent_list: &[u8]) -> Vec<u8> {
    let mut remaining_list = Vec::new();
    for path in parse(recent_list).into_iter().filter(|path| path != root) {
        remaining_list.extend(crate::platform::bytes(path.as_os_str()));
        remaining_list.push(b'\n');
    }

    remaining_list
}

/// Список недавних проектов с `root` на первом месте, не длиннее `MAX_RECENT_PROJECTS`. Путь с
/// переводом строки в список не попадает: он разбил бы его.
pub fn promote(root: &Path, recent_list: &[u8]) -> Vec<u8> {
    let root = crate::platform::bytes(root.as_os_str());
    if root.contains(&b'\n') {
        return recent_list.to_vec();
    }
    let other_projects = parse(recent_list)
        .into_iter()
        .filter(|path| crate::platform::bytes(path.as_os_str()) != root);
    let mut new_list = root.to_vec();
    for path in other_projects.take(MAX_RECENT_PROJECTS - 1) {
        new_list.push(b'\n');
        new_list.extend(crate::platform::bytes(path.as_os_str()));
    }
    new_list.push(b'\n');

    new_list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_name_keeps_short_paths_and_hashes_long_ones() {
        assert_eq!(session_name(Path::new("/home/a/p")), "%home%a%p");
        let deep_path = PathBuf::from(format!("/{}", "каталог/".repeat(40)));
        let name = session_name(&deep_path);
        assert!(name.len() <= 255, "{}", name.len());
        assert_ne!(name, session_name(&deep_path.join("x")));
        // `%` в самом пути не путается с `%` вместо `/`.
        assert_ne!(
            session_name(Path::new("/x/a%b")),
            session_name(Path::new("/x/a/b"))
        );
    }

    #[test]
    fn opened_project_moves_to_the_top_of_the_recent_list() {
        let recent_list = promote(Path::new("/a"), b"");
        assert_eq!(recent_list, b"/a\n");
        let recent_list = promote(Path::new("/b"), &recent_list);
        assert_eq!(recent_list, b"/b\n/a\n");
        assert_eq!(promote(Path::new("/a"), &recent_list), b"/a\n/b\n");
        assert_eq!(parse(&recent_list), [Path::new("/b"), Path::new("/a")]);
        // Путь с переводом строки не запоминается.
        assert_eq!(promote(Path::new("/c\nd"), &recent_list), recent_list);

        let mut recent_list = Vec::new();
        for index in 0..MAX_RECENT_PROJECTS + 5 {
            recent_list = promote(Path::new(&format!("/p{index}")), &recent_list);
        }
        let projects = parse(&recent_list);
        assert_eq!(projects.len(), MAX_RECENT_PROJECTS);
        assert_eq!(
            projects[0],
            Path::new(&format!("/p{}", MAX_RECENT_PROJECTS + 4))
        );
    }
}
