//! Команды оболочки `sh`: запуск, запись слов и готовые команды для терминала.

mod path_words;

use std::{
    ffi::{OsStr, OsString},
    ops::RangeInclusive,
    path::Path,
};

pub use path_words::with_paths;

use crate::{infra::failure::Failure, platform::ScriptSample, text::UiText};

/// Коды, с которыми оболочка сообщает, что программу нельзя запустить или что её нет.
const NOT_STARTED: RangeInclusive<i32> = 126..=127;
/// Коды, с которыми оболочка сообщает, что программу прервал сигнал: 128 и номер сигнала.
const KILLED: RangeInclusive<i32> = 129..=159;

/// Программы, которые выполняют команду за ключом `-c`.
const SHELLS: [&str; 12] = [
    "sh", "bash", "dash", "zsh", "ksh", "ksh93", "mksh", "lksh", "oksh", "ash", "yash", "posh",
];

/// Длинные ключи bash, которые пишут и с одним дефисом: буквы в них - не отдельные ключи.
const LONG_FLAGS: [&str; 10] = [
    "debugger",
    "init-file",
    "login",
    "noediting",
    "noprofile",
    "norc",
    "posix",
    "rcfile",
    "restricted",
    "verbose",
];
/// Те из них, за которыми стоит значение.
const FILE_FLAGS: [&str; 2] = ["init-file", "rcfile"];

/// Образец своей проверки кода.
pub const CHECK_SAMPLE: Option<ScriptSample> = Some(ScriptSample {
    extension: "sh",
    program: "sh",
    text: UiText::CheckTemplate,
    note: UiText::NewCheckNote,
});

/// Командная ли оболочка программа `name`.
pub fn is_shell(name: &str) -> bool {
    SHELLS.contains(&name)
}

/// Разбор слов за именем оболочки: стоит ли дальше ещё одна команда. Её задаёт ключ `-c`, в том
/// числе слитный с другими (`-ec`, `-ceu`), а сама она - первое слово после всех ключей.
#[derive(Debug, Default)]
struct ShellFlags {
    has_command: bool,
    /// Сколько следующих слов - значения прочитанных ключей.
    value_count: usize,
    /// Дальше ключей нет.
    is_finished: bool,
    /// Первое слово после ключей прочитано.
    has_operand: bool,
}

impl ShellFlags {
    /// Команда ли следующее слово, если оно не ключ.
    fn is_command_next(&self) -> bool {
        self.has_command && self.value_count == 0 && !self.has_operand
    }

    fn is_flag(&self, word: &str) -> bool {
        !self.is_finished && word.len() > 1 && word.starts_with(['-', '+'])
    }

    fn read(&mut self, word: &str) {
        if self.value_count > 0 {
            self.value_count -= 1;
        } else if !self.is_flag(word) {
            (self.is_finished, self.has_operand) = (true, true);
        } else if word == "--" {
            self.is_finished = true;
        } else if let Some(name) = (word.strip_prefix("--"))
            .or_else(|| word.get(1..).filter(|name| LONG_FLAGS.contains(name)))
        {
            self.value_count = usize::from(FILE_FLAGS.contains(&name));
        } else {
            self.has_command |= word.starts_with('-') && word.contains('c');
            self.value_count = word.matches(['o', 'O']).count();
        }
    }
}

/// Команда среди слов `arguments` за именем оболочки; `None` - оболочка исполняет файл или ввод.
pub fn nested_command(arguments: &[String]) -> Option<&str> {
    let mut flags = ShellFlags::default();
    for word in arguments {
        if flags.is_command_next() && !flags.is_flag(word) {
            return Some(word);
        }
        flags.read(word);
    }

    None
}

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

/// Путь для буфера обмена, где лежит только текст: путь в UTF-8 - как есть, а другой - словом
/// `$'..'`, в котором оболочка видит его настоящие байты.
pub fn copied_path(path: &Path) -> String {
    if let Some(path) = path.to_str() {
        return path.to_owned();
    }
    let mut word = String::from("$'");
    for chunk in super::bytes(path.as_os_str()).utf8_chunks() {
        for char in chunk.valid().chars() {
            match char {
                '\\' | '\'' => word.extend(['\\', char]),
                _ if char.is_ascii_control() => {
                    word.push_str(&format!("\\x{:02x}", u32::from(char)));
                }
                _ => word.push(char),
            }
        }
        for byte in chunk.invalid() {
            word.push_str(&format!("\\x{byte:02x}"));
        }
    }
    word.push('\'');

    word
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
    fn copied_path_keeps_its_bytes_for_the_shell() {
        let copied = |bytes: &[u8]| copied_path(Path::new(OsStr::from_bytes(bytes)));
        assert_eq!(copied("/a б/c\\d".as_bytes()), "/a б/c\\d");
        assert_eq!(copied(b"/a\xff'\\\n/\xd1\x8f"), r"$'/a\xff\'\\\x0a/я'");
    }

    #[test]
    fn home_is_quoted_and_the_unprintable_one_is_left_to_the_shell() {
        assert_eq!(quoted_home(Path::new("/h")), "/h");
        assert_eq!(quoted_home(Path::new("/мой дом")), "'/мой дом'");
        let unprintable = Path::new(OsStr::from_bytes(b"/\xff"));
        assert_eq!(quoted_home(unprintable), "\"$HOME\"");
    }
}
