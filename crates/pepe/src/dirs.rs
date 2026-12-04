//! Каталоги редактора по правилам XDG, имена файлов на диске, `~/` в путях и командах.

use std::{
    env,
    path::{Path, PathBuf},
};

pub fn home() -> Option<PathBuf> {
    env::var_os("HOME").map(PathBuf::from)
}

/// `$<variable>/pepe`, по умолчанию `~/<fallback>/pepe`.
fn xdg(variable: &str, fallback: &str) -> Option<PathBuf> {
    let base = env::var_os(variable).map(PathBuf::from);
    let base = base.or_else(|| Some(home()?.join(fallback)))?;

    Some(base.join("pepe"))
}

/// Каталог состояния: сеансы, недавние проекты, окно, чаты, лог.
pub fn state() -> Option<PathBuf> {
    xdg("XDG_STATE_HOME", ".local/state")
}

pub fn cache() -> Option<PathBuf> {
    xdg("XDG_CACHE_HOME", ".cache")
}

pub fn config() -> Option<PathBuf> {
    xdg("XDG_CONFIG_HOME", ".config")
}

/// Каталог данных: `$XDG_DATA_HOME`, по умолчанию `~/.local/share`, без подкаталога редактора.
pub fn data_home() -> Option<PathBuf> {
    let data = env::var_os("XDG_DATA_HOME").map(PathBuf::from);

    data.or_else(|| Some(home()?.join(".local/share")))
}

pub fn data() -> Option<PathBuf> {
    Some(data_home()?.join("pepe"))
}

/// Хеш FNV-1a: один и тот же при любой версии компилятора, поэтому им дополняются имена
/// файлов и каталогов на диске.
pub fn stable_hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// `~/` в начале слов команды `command` - домашний каталог `home`.
pub fn expand_home(command: &str, home: &Path) -> String {
    let mut expanded = String::with_capacity(command.len());
    let mut start = true;
    let mut rest = command;
    while let Some(sign) = rest.chars().next() {
        if start && rest.starts_with("~/") {
            expanded.push_str(&home.to_string_lossy());
            rest = &rest[1..];
            start = false;
            continue;
        }
        expanded.push(sign);
        start = sign.is_whitespace();
        rest = &rest[sign.len_utf8()..];
    }

    expanded
}

/// Путь `path` с домашним каталогом `home` в начале, записанным как `~`.
pub fn shorten_home(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if !home.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_is_expanded_only_at_word_starts_and_shortened_back() {
        let command = "sh ~/a/x~/b.sh '~/c' ~/d";
        assert_eq!(
            expand_home(command, Path::new("/h")),
            "sh /h/a/x~/b.sh '~/c' /h/d"
        );
        let path = Path::new("/h/.config/pepe/checks/a.sh");
        assert_eq!(
            shorten_home(path, Path::new("/h")),
            "~/.config/pepe/checks/a.sh"
        );
        assert_eq!(
            shorten_home(path, Path::new("/other")),
            "/h/.config/pepe/checks/a.sh"
        );
        assert_eq!(
            shorten_home(path, Path::new("")),
            "/h/.config/pepe/checks/a.sh"
        );
    }

    #[test]
    fn stable_hash_is_fnv_1a() {
        assert_eq!(stable_hash(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(stable_hash(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
