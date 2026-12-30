//! Команды оболочки `sh`: запуск, запись слов и готовые команды для терминала.

use std::{
    ffi::{OsStr, OsString},
    ops::RangeInclusive,
    path::Path,
};

use crate::{infra::failure::Failure, platform::ScriptSample, text::UiText};

/// Коды, с которыми оболочка сообщает, что программу нельзя запустить или что её нет.
const NOT_STARTED: RangeInclusive<i32> = 126..=127;
/// Коды, с которыми оболочка сообщает, что программу прервал сигнал: 128 и номер сигнала.
const KILLED: RangeInclusive<i32> = 129..=159;

/// Образец своей проверки кода.
pub const CHECK_SAMPLE: Option<ScriptSample> = Some(ScriptSample {
    extension: "sh",
    program: "sh",
    text: UiText::CheckTemplate,
    note: UiText::NewCheckNote,
});

/// Программа и аргументы, которые выполняют команду оболочки `command`.
pub fn command(command: &OsStr) -> Result<Vec<OsString>, Failure> {
    Ok(vec!["sh".into(), "-c".into(), command.to_owned()])
}

/// Говорит ли код выхода оболочки `code`, что программа не запустилась или прервана.
pub fn is_failure(code: i32) -> bool {
    NOT_STARTED.contains(&code) || KILLED.contains(&code)
}

/// Записывает слово для команды оболочки: слово с пробелами или знаками оболочки берётся в
/// одинарные кавычки.
pub fn quoted(word: &str) -> String {
    let is_plain = |char: char| char.is_ascii_alphanumeric() || "-._/:@%+=,".contains(char);
    match !word.is_empty() && word.chars().all(is_plain) {
        true => word.to_owned(),
        false => format!("'{}'", word.replace('\'', "'\\''")),
    }
}

/// То же, что `quoted`, для пути: байты, которые не складываются в UTF-8, остаются прежними.
pub fn quoted_path(path: &Path) -> OsString {
    if let Some(path) = path.to_str() {
        return quoted(path).into();
    }
    let mut quoted_bytes = vec![b'\''];
    for &byte in super::bytes(path.as_os_str()) {
        match byte {
            b'\'' => quoted_bytes.extend(b"'\\''"),
            _ => quoted_bytes.push(byte),
        }
    }
    quoted_bytes.push(b'\'');

    super::os_string(quoted_bytes)
}

/// Домашний каталог `home` для команды оболочки. Путь не в UTF-8 в текст команды не ложится: его
/// подставляет сама оболочка.
pub fn quoted_home(home: &Path) -> String {
    (home.to_str()).map_or_else(|| "\"$HOME\"".into(), quoted)
}

/// Команда, которая собирает каталог `directory` командой `build` и ставит его на место целиком:
/// прерванная сборка не сойдёт за готовую. `build` получает имя соседнего каталога, уже записанное
/// для оболочки.
pub fn build_directory_command(
    directory: &Path,
    build: impl FnOnce(&str) -> String,
) -> Option<String> {
    let directory = directory.to_string_lossy();
    let part = quoted(&format!("{directory}.part"));
    let directory = quoted(&directory);
    let build = build(&part);

    Some(format!(
        "rm -rf {part} && {build} && rm -rf {directory} && mv {part} {directory}"
    ))
}

/// Команда, которая скачивает архив `.tar.gz` с адреса `url`, сверяет SHA-256 и распаковывает в
/// каталог `directory`.
pub fn unpack_archive_command(directory: &Path, url: &str, sha256: &str) -> Option<String> {
    let url = quoted(url);
    let sum = quoted(&format!("{sha256}  p.tar.gz"));

    build_directory_command(directory, |part| {
        format!(
            "mkdir -p {part} && cd {part} && curl -sSfLo p.tar.gz {url} && \
             echo {sum} | sha256sum -c && tar xzf p.tar.gz && rm p.tar.gz"
        )
    })
}

#[cfg(test)]
mod tests {
    use std::{os::unix::ffi::OsStrExt, time::Duration};

    use super::*;
    use crate::infra::process::call;

    #[test]
    fn quoted_words_reach_the_shell_intact() {
        assert_eq!(quoted("/a/b-1.0@x"), "/a/b-1.0@x");
        for word in [
            "",
            "мой проект",
            "https://x/a?b=1&c=$d",
            "it's",
            "~",
            "a\nb",
        ] {
            let words = command(format!("printf %s {}", quoted(word)).as_ref()).unwrap();
            let output = call(&words[0], &words[1..], None, None, Duration::from_secs(10));
            assert_eq!(output.as_deref(), Ok(word));
        }
    }

    #[test]
    fn home_is_quoted_and_the_unprintable_one_is_left_to_the_shell() {
        assert_eq!(quoted_home(Path::new("/h")), "/h");
        assert_eq!(quoted_home(Path::new("/мой дом")), "'/мой дом'");
        let unprintable = Path::new(OsStr::from_bytes(b"/\xff"));
        assert_eq!(quoted_home(unprintable), "\"$HOME\"");
    }
}
