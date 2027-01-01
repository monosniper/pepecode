//! Подстановка путей в команду оболочки: путь остаётся одним словом и ничего не запускает, где бы ни
//! стояло его место - без кавычек, в кавычках или в команде, вложенной в другую (`sh -c "..."`).

use std::{ffi::OsString, path::Path};

use super::ShellFlags;

/// Что окружает место в команде, от внешнего к внутреннему.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Context {
    Single,
    Double,
    /// Текст кавычек - команда для оболочки за ключом `-c`.
    Script,
    /// `$(...)`: кавычки внутри считаются с начала.
    Substitution,
    Backticks,
    Parentheses,
}

/// Команда `command`, в которой вместо каждого `placeholder` стоят пути `paths` через пробел.
pub fn with_paths(command: &str, placeholder: &str, paths: &[&Path]) -> OsString {
    let mut reader = Reader::default();
    let mut text = Vec::with_capacity(command.len());
    let mut rest = command;
    while let Some(char) = rest.chars().next() {
        if rest.starts_with(placeholder) {
            text.extend(path_words(paths, &reader.contexts));
            reader.word_text().push_str(placeholder);
            rest = &rest[placeholder.len()..];
            continue;
        }
        let length = reader.read(char, &rest[char.len_utf8()..]);
        text.extend_from_slice(&rest.as_bytes()[..length]);
        rest = &rest[length..];
    }

    crate::platform::os_string(text)
}

/// Разбор команды: чем окружено нынешнее место и какие слова стоят перед ним.
#[derive(Debug, Default)]
struct Reader {
    contexts: Vec<Context>,
    /// Начатое слово нынешней простой команды.
    word: Option<String>,
    /// Слова за оболочкой, если она была среди слов команды: `timeout 60 bash -c`.
    shell_flags: Option<ShellFlags>,
}

impl Reader {
    /// Разбирает знак `char`, за которым стоит `next_text`. Возвращает, сколько байт прочитано.
    fn read(&mut self, char: char, next_text: &str) -> usize {
        let next_char = next_text.chars().next();
        let is_in_single = self.contexts.last() == Some(&Context::Single);
        match char {
            '\\' if self.has_fence(Context::Double) && next_char == Some('"') => {
                self.quote(Context::Double);

                return 2;
            }
            '\\' if !is_in_single => {
                self.word_text().push(char);

                return 1 + next_char.map_or(0, char::len_utf8);
            }
            '"' | '\'' => {
                let quote = match char {
                    '"' => Context::Double,
                    _ => Context::Single,
                };
                match self.fence(quote) {
                    Some(fence) => self.contexts.truncate(fence),
                    None => self.quote(quote),
                }
            }
            '$' if !is_in_single && next_char == Some('(') => {
                self.enter(Context::Substitution);

                return 2;
            }
            '`' if !is_in_single => {
                match (self.contexts.iter()).rposition(|it| *it == Context::Backticks) {
                    Some(start) => self.contexts.truncate(start),
                    None => self.enter(Context::Backticks),
                }
            }
            _ if self.is_in_quotes() => self.word_text().push(char),
            '(' => self.enter(Context::Parentheses),
            ')' => {
                let is_opened = matches!(
                    self.contexts.last(),
                    Some(Context::Parentheses | Context::Substitution)
                );
                if is_opened {
                    self.contexts.pop();
                }
                self.start_command();
            }
            ';' | '&' | '|' | '\n' => self.start_command(),
            _ if char.is_whitespace() => self.end_word(),
            _ => self.word_text().push(char),
        }

        char.len_utf8()
    }

    fn word_text(&mut self) -> &mut String {
        self.word.get_or_insert_default()
    }

    fn is_in_quotes(&self) -> bool {
        matches!(
            self.contexts.last(),
            Some(Context::Single | Context::Double)
        )
    }

    /// Место кавычек `quote`, в которых лежит нынешняя вложенная команда: такая же кавычка кончает
    /// её, что бы ни было открыто внутри.
    fn fence(&self, quote: Context) -> Option<usize> {
        let is_fresh =
            |context: &Context| matches!(context, Context::Substitution | Context::Backticks);
        let start = (self.contexts.iter().rposition(is_fresh)).map_or(0, |index| index + 1);

        (start..self.contexts.len()).find(|&index| {
            self.contexts[index] == quote && self.contexts.get(index + 1) == Some(&Context::Script)
        })
    }

    fn has_fence(&self, quote: Context) -> bool {
        self.fence(quote).is_some()
    }

    /// Кавычка `quote`: кончает начатое ею, внутри другой - обычный знак, а снаружи начинает новое.
    fn quote(&mut self, quote: Context) {
        if self.contexts.last() == Some(&quote) {
            self.contexts.pop();
        } else if self.is_in_quotes() {
            self.word_text()
                .push(if quote == Context::Double { '"' } else { '\'' });
        } else {
            let is_command_next =
                (self.shell_flags.as_ref()).is_some_and(ShellFlags::is_command_next);
            let is_script = self.word.is_none() && is_command_next;
            // Слово в кавычках есть, даже если оно пустое.
            self.word_text();
            self.contexts.push(quote);
            if is_script {
                self.enter(Context::Script);
            }
        }
    }

    fn enter(&mut self, context: Context) {
        self.contexts.push(context);
        self.start_command();
    }

    fn end_word(&mut self) {
        if let Some(word) = self.word.take() {
            let name = word.rsplit('/').next().unwrap_or_default();
            if super::is_shell(name) {
                self.shell_flags = Some(ShellFlags::default());
            } else if let Some(flags) = &mut self.shell_flags {
                flags.read(&word);
            }
        }
    }

    fn start_command(&mut self) {
        self.word = None;
        self.shell_flags = None;
    }
}

/// Пути `paths` через пробел, записанные для места, которое окружает `contexts`.
fn path_words(paths: &[&Path], contexts: &[Context]) -> Vec<u8> {
    let innermost = contexts.last();
    let word = |path: &&Path| match innermost {
        Some(Context::Single | Context::Double) => {
            crate::platform::bytes(path.as_os_str()).to_vec()
        }
        _ => crate::platform::bytes(&super::quoted_path(path)).to_vec(),
    };
    let mut words: Vec<Vec<u8>> = paths.iter().map(word).collect();
    let mut outer_contexts = contexts.iter().rev().peekable();
    // В кавычках каждый путь закрывает их за собой, а следующий открывает снова.
    let separator: &[u8] = match innermost {
        Some(quote @ (Context::Single | Context::Double)) => {
            words = words.iter().map(|word| escaped(word, *quote)).collect();
            outer_contexts.next();

            if *quote == Context::Double {
                b"\" \""
            } else {
                b"' '"
            }
        }
        _ => b" ",
    };
    let mut text = words.join(separator);
    // Двойные кавычки вокруг подстановки на текст в ней не действуют.
    let mut is_in_substitution = false;
    for context in outer_contexts {
        match context {
            Context::Double if is_in_substitution => {}
            Context::Substitution => is_in_substitution = true,
            Context::Backticks => {
                text = escaped(&text, Context::Backticks);
                is_in_substitution = true;
            }
            _ => text = escaped(&text, *context),
        }
    }

    text
}

/// Текст `text`, который внутри `context` читается без изменений.
fn escaped(text: &[u8], context: Context) -> Vec<u8> {
    let special: &[u8] = match context {
        Context::Single => {
            return text
                .split(|&byte| byte == b'\'')
                .collect::<Vec<_>>()
                .join(&b"'\\''"[..]);
        }
        Context::Double => b"\\\"$`",
        Context::Backticks => b"\\`",
        Context::Script | Context::Substitution | Context::Parentheses => b"",
    };
    let mut escaped_text = Vec::with_capacity(text.len());
    for &byte in text {
        if special.contains(&byte) {
            escaped_text.push(b'\\');
        }
        escaped_text.push(byte);
    }

    escaped_text
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt, path::PathBuf, process::Command};

    use super::*;

    /// Вывод команды `command`, в которую подставлены пути `paths`.
    fn output(command: &str, paths: &[&Path]) -> Vec<u8> {
        let command = with_paths(command, "{files}", paths);
        let output = Command::new("sh").arg("-c").arg(&command).output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{}: {errors}", command.display());

        output.stdout
    }

    /// Имя файла чужого проекта не запускает программ и не рвётся на слова, как бы ни были
    /// расставлены кавычки в команде.
    #[test]
    fn path_is_one_plain_word_in_any_quotes() {
        let names: [&[u8]; 7] = [
            b"a.sql",
            "имя с пробелом.sql".as_bytes(),
            b"$(echo ran).sql",
            b"`echo ran` $HOME.sql",
            b"it's \"quoted\".sql",
            b"back\\slash\\\\.sql",
            b"\xff\n;*.sql",
        ];
        let commands = [
            "printf %s {files}",
            "printf %s \"{files}\"",
            "printf %s '{files}'",
            "sh -c 'printf %s {files}'",
            "sh -c \"printf %s {files}\"",
            "sh -c \"printf %s '{files}'\"",
            "sh -c \"printf %s \\\"{files}\\\"\"",
            "sh -c 'printf %s \"{files}\"'",
            "nice '/bin/sh' -ec \"true; printf %s {files}\" && true",
            "sh -ce 'printf %s {files}'",
            "sh -c -e 'printf %s {files}'",
            "sh -ceo noglob 'printf %s {files}'",
            "sh -c -- 'printf %s {files}'",
            "sh -e -o noglob -c \"printf %s {files}\"",
            "printf %s \"$(printf %s {files})\"",
            "printf %s \"$(printf %s \"{files}\")\"",
            "printf %s \"`printf %s {files}`\"",
            "sh -c 'printf %s \"$(printf %s {files})\"'",
            "true \"it's\" \\' ; printf %s {files}",
            "(printf %s {files})",
        ];
        for name in names {
            let path = PathBuf::from("/p").join(OsStr::from_bytes(name));
            for command in commands {
                assert_eq!(
                    String::from_utf8_lossy(&output(command, &[&path])),
                    path.to_string_lossy(),
                    "{command}"
                );
            }
        }
    }

    /// Вложенная команда узнаётся у любой оболочки; слова за ней и за файлом - не команды.
    #[test]
    fn nested_command_is_escaped_in_every_shell() {
        let path = Path::new("/p/$(echo ran).sql");
        let nested = |shell: &str| format!("{shell} -c 'cat '\\''/p/$(echo ran).sql'\\'''");
        for shell in [
            "ash",
            "mksh",
            "/bin/ksh93",
            "yash",
            "bash -norc",
            "bash --rcfile c",
        ] {
            let command = format!("{shell} -c 'cat {{files}}'");
            assert_eq!(*with_paths(&command, "{files}", &[path]), *nested(shell));
        }
        for command in [
            "bash x.sh -c '{files}'",
            "sh -c true '{files}'",
            "bash -norc '{files}'",
        ] {
            let plain = command.replace("{files}", "/p/$(echo ran).sql");
            assert_eq!(*with_paths(command, "{files}", &[path]), *plain);
        }
    }

    #[test]
    fn part_of_a_word_stays_with_the_path() {
        let path = Path::new("/p/a b.sql");
        for command in [
            "printf %s --path={files}",
            "printf %s \"--path={files}\"",
            "printf %s '--path={files}'",
        ] {
            assert_eq!(output(command, &[path]), b"--path=/p/a b.sql", "{command}");
        }
    }

    #[test]
    fn several_paths_are_words_of_their_own() {
        let paths = [Path::new("/a b"), Path::new("/it's")];
        for command in [
            "printf '%s|' {files}",
            "printf '%s|' \"{files}\"",
            "printf '%s|' '{files}'",
            "sh -c \"printf '%s|' {files}\"",
            "sh -c 'printf \"%s|\" \"{files}\"'",
        ] {
            assert_eq!(output(command, &paths), b"/a b|/it's|", "{command}");
        }
    }
}
