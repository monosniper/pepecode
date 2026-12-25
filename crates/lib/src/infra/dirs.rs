//! Хеш для имён файлов на диске; замена `~/` в командах на домашний каталог и обратно.

use std::{ffi::OsString, path::Path};

/// Хеш FNV-1a. Он не зависит от версии компилятора, поэтому им дополняются имена файлов и каталогов
/// на диске.
pub fn stable_hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Слово команды или путь, в котором `~/` в начале заменено на домашний каталог `home`.
pub fn expand_home(word: &str, home: &Path) -> OsString {
    match word.strip_prefix("~/") {
        Some(rest) => home.join(rest).into_os_string(),
        None => word.into(),
    }
}

/// Заменяет `~/` в начале слов команды оболочки `command` на домашний каталог `home`, взятый в
/// кавычки, если они ему нужны. Путь не в UTF-8 в текст команды не ложится: его подставляет сама
/// оболочка.
pub fn expand_home_in_shell(command: &str, home: &Path) -> String {
    let home = (home.to_str()).map_or("\"$HOME\"".into(), crate::infra::process::quoted);
    let mut expanded_command = String::with_capacity(command.len());
    let mut is_word_start = true;
    let mut rest = command;
    while let Some(char) = rest.chars().next() {
        if is_word_start && rest.starts_with("~/") {
            expanded_command.push_str(&home);
            rest = &rest[1..];
            is_word_start = false;
            continue;
        }
        expanded_command.push(char);
        is_word_start = char.is_whitespace();
        rest = &rest[char.len_utf8()..];
    }

    expanded_command
}

/// Записывает домашний каталог `home` в начале пути `path` как `~`.
pub fn shorten_home(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if !home.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    use super::*;

    #[test]
    fn home_is_expanded_only_at_word_starts_and_shortened_back() {
        let command = "sh ~/a/x~/b.sh '~/c' ~/d";
        assert_eq!(
            expand_home_in_shell(command, Path::new("/h")),
            "sh /h/a/x~/b.sh '~/c' /h/d"
        );
        assert_eq!(
            expand_home_in_shell("~/a", Path::new(OsStr::from_bytes(b"/\xff"))),
            "\"$HOME\"/a"
        );
        assert_eq!(
            expand_home_in_shell("~/a", Path::new("/дом с пробелом")),
            "'/дом с пробелом'/a"
        );
        assert_eq!(expand_home("~/a", Path::new("/h m")), "/h m/a");
        assert_eq!(expand_home("x~/a", Path::new("/h m")), "x~/a");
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
