//! Проекты в каталоге состояния: недавние и имя файла сеанса.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use crate::infra::util::{STATE, read_regular};

/// Файл со списком недавних проектов в каталоге состояния `state`: по пути в строке,
/// последний открытый первым.
pub fn store(state: &Path) -> PathBuf {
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
    let listed = state.and_then(|state| read_regular(&store(state), STATE).ok());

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
}
