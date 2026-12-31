//! Команда git: аргументы и ввод. Собирают её только запросы и команды `vcs`, поэтому пути, ревизии
//! и ключи стоят в ней там, где git не примет одно за другое.

use std::{
    ffi::{OsStr, OsString},
    path::Path,
};

use super::path::RepoPath;
use crate::{
    infra::failure::Failure,
    platform,
    text::{Phrase, UiText, shown},
};

/// Подкоманды, которые ключа `--end-of-options` не знают: git до 2.44 принял бы его за ревизию или
/// путь.
const NO_END_OF_OPTIONS: &[&str] = &["blame", "checkout", "commit-tree", "reset"];

/// Команда git вместе с тем, что она прочтёт из ввода.
#[derive(Clone, Debug, PartialEq)]
pub struct GitArgs {
    /// Общие ключи: они стоят до подкоманды.
    common: Vec<OsString>,
    subcommand: &'static str,
    arguments: Vec<OsString>,
    input: Option<Vec<u8>>,
    /// Путь, который система не передаст программе: такую команду не запускают.
    unwritable: Option<RepoPath>,
}

impl GitArgs {
    pub(in crate::vcs) fn new(subcommand: &'static str) -> Self {
        GitArgs {
            common: Vec::new(),
            subcommand,
            arguments: Vec::new(),
            input: None,
            unwritable: None,
        }
    }

    pub(in crate::vcs) fn option(self, option: &'static str) -> Self {
        self.options(&[option])
    }

    pub(in crate::vcs) fn options(mut self, options: &[&'static str]) -> Self {
        self.arguments.extend(options.iter().map(OsString::from));

        self
    }

    /// Слово, которое составил сам редактор: ключ со значением, формат, имя удалённого, ссылка.
    pub(in crate::vcs) fn word(mut self, word: impl Into<String>) -> Self {
        self.arguments.push(word.into().into());

        self
    }

    /// Каталог на диске.
    pub(in crate::vcs) fn directory(mut self, directory: &Path) -> Self {
        self.arguments.push(directory.into());

        self
    }

    /// Ревизии: имена веток и хеши, которые за ключ git не примет, с чего бы они ни начинались.
    /// Ключи после них не ставят.
    pub(in crate::vcs) fn revisions(mut self, revisions: &[&str]) -> Self {
        let has_end = !NO_END_OF_OPTIONS.contains(&self.subcommand);
        if has_end {
            self.arguments.push("--end-of-options".into());
        }
        self.arguments
            .extend(revisions.iter().map(|revision| -> OsString {
                match revision.starts_with('-') && !has_end {
                    // Так начинается только имя ветки: полное имя на ключ не похоже.
                    true => format!("refs/heads/{revision}").into(),
                    false => revision.into(),
                }
            }));

        self
    }

    /// Слово из `start` и пути `path`.
    fn path_word(mut self, start: &[u8], path: &RepoPath) -> Self {
        match platform::os_str(&[start, path.bytes()].concat()) {
            Some(word) => self.arguments.push(word.to_owned()),
            None => self.unwritable = Some(path.clone()),
        }

        self
    }

    /// Один файл у подкоманды, которая берёт имя, а не шаблон.
    pub(in crate::vcs) fn file(self, path: &RepoPath) -> Self {
        self.option("--").path_word(b"", path)
    }

    /// Аргумент, в котором путь стоит вместе с другим: `-L1,2:путь`, `ревизия:путь`.
    pub(in crate::vcs) fn word_with_path(self, start: &str, path: &RepoPath) -> Self {
        self.path_word(start.as_bytes(), path)
    }

    /// Путей у команды нет: без этого git искал бы ещё и файл с именем ревизии.
    pub(in crate::vcs) fn without_paths(self) -> Self {
        self.option("--")
    }

    /// Та же команда с настройками `ключ=значение`: сценарию нужен один и тот же автор коммитов.
    #[cfg(any(test, feature = "tests", feature = "measure"))]
    pub fn with_settings(mut self, settings: &[&str]) -> Self {
        for setting in settings.iter().rev() {
            let setting = ["-c".into(), OsString::from(setting)];
            self.common.splice(0..0, setting);
        }

        self
    }

    pub fn subcommand(&self) -> &'static str {
        self.subcommand
    }

    /// Почему команду не запустить: пути, который в ней стоит, системе не передать.
    pub(super) fn refusal(&self) -> Option<Failure> {
        let path = self.unwritable.as_ref()?;

        Some(Failure::from(UiText::NameNotWritable).of(Phrase::OfFile(shown(path.shown()))))
    }

    /// То, что стоит после подкоманды.
    pub fn own_arguments(&self) -> &[OsString] {
        &self.arguments
    }

    /// Все аргументы по порядку.
    pub fn arguments(&self) -> impl Iterator<Item = &OsStr> {
        let common = self.common.iter().map(OsString::as_os_str);
        let own = self.arguments.iter().map(OsString::as_os_str);

        (common.chain([OsStr::new(self.subcommand)])).chain(own)
    }

    pub fn input_bytes(&self) -> Option<&[u8]> {
        self.input.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(args: &GitArgs) -> Vec<&str> {
        args.arguments().filter_map(OsStr::to_str).collect()
    }

    #[test]
    fn revision_is_never_an_option() {
        let log = GitArgs::new("log").revisions(&["-x"]).without_paths();
        assert_eq!(words(&log), ["log", "--end-of-options", "-x", "--"]);
        let checkout = GitArgs::new("checkout").revisions(&["-x"]);
        assert_eq!(words(&checkout), ["checkout", "refs/heads/-x"]);
        let checkout = GitArgs::new("checkout").revisions(&["main"]);
        assert_eq!(words(&checkout), ["checkout", "main"]);
    }
}
