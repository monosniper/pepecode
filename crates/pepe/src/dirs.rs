//! Каталоги редактора по правилам XDG и имена файлов на диске.

use std::{env, path::PathBuf};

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_hash_is_fnv_1a() {
        assert_eq!(stable_hash(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(stable_hash(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
