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

/// Подкоманды, которые читают пути из ввода (`--pathspec-from-file`): так нет ни предела длины
/// командной строки, ни вопроса, где кончаются ключи. Прочие получают пути после `--`.
const PATHS_IN_INPUT: &[&str] = &[
    "add", "checkout", "commit", "reset", "restore", "rm", "stash",
];

/// Подкоманды, которые ключа `--end-of-options` не знают: git до 2.44 принял бы его за ревизию или
/// путь.
const NO_END_OF_OPTIONS: &[&str] = &["blame", "checkout", "commit-tree", "reset"];

/// Знак, с которым git берёт путь буквально: `*`, `[id]` и `:` в имени - просто знаки. Общий ключ
/// `--literal-pathspecs` не годится: git передаёт его хукам, и их собственные шаблоны перестают
/// работать.
const LITERAL: &[u8] = b":(literal)";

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

    /// Ключ самого git, а не подкоманды.
    pub(in crate::vcs) fn common_option(mut self, option: &'static str) -> Self {
        self.common.push(option.into());

        self
    }

    /// Настройка `ключ=значение`, которая действует только в этой команде.
    pub(in crate::vcs) fn setting(mut self, setting: impl Into<OsString>) -> Self {
        self.common.extend(["-c".into(), setting.into()]);

        self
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

    /// Файлы и директории, которых касается команда.
    pub(in crate::vcs) fn paths<'a>(self, paths: impl IntoIterator<Item = &'a RepoPath>) -> Self {
        if PATHS_IN_INPUT.contains(&self.subcommand) {
            let mut input = Vec::new();
            for path in paths {
                for part in [LITERAL, path.bytes(), b"\0"] {
                    input.extend_from_slice(part);
                }
            }

            return self
                .options(&["--pathspec-from-file=-", "--pathspec-file-nul"])
                .input(input);
        }
        let args = self.without_paths();

        (paths.into_iter()).fold(args, |args, path| args.path_word(LITERAL, path))
    }

    /// Пути, которые подкоманда берёт из ввода с ключами `-z --stdin` как есть, а не как шаблоны.
    pub(in crate::vcs) fn names_in_input<'a>(
        self,
        paths: impl IntoIterator<Item = &'a RepoPath>,
    ) -> Self {
        let mut input = Vec::new();
        for path in paths {
            input.extend_from_slice(path.bytes());
            input.push(0);
        }

        self.options(&["-z", "--stdin"]).input(input)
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

    /// Команда из слов, какими её набрали бы в терминале: тесты запускают и такие, которых нет у
    /// редактора.
    #[cfg(any(test, feature = "tests", feature = "measure"))]
    pub fn of_words(words: &[&str]) -> Self {
        let name_index = super::git::command_index(words);
        let to_os_string = |word: &&str| OsString::from(word);

        GitArgs {
            common: words[..name_index].iter().map(to_os_string).collect(),
            subcommand: String::leak(words[name_index].to_owned()),
            arguments: words[name_index + 1..].iter().map(to_os_string).collect(),
            input: None,
            unwritable: None,
        }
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

    pub(in crate::vcs) fn input(mut self, input: impl Into<Vec<u8>>) -> Self {
        self.input = Some(input.into());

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
        self.arguments_with(&[])
    }

    /// То же, но сразу за подкомандой стоят ключи `options`.
    pub(super) fn arguments_with(
        &self,
        options: &'static [&'static str],
    ) -> impl Iterator<Item = &OsStr> {
        let common = self.common.iter().map(OsString::as_os_str);
        let own = self.arguments.iter().map(OsString::as_os_str);
        let options = options.iter().map(OsStr::new);

        (common.chain([OsStr::new(self.subcommand)]))
            .chain(options)
            .chain(own)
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
    fn paths_go_to_the_input_or_after_the_dashes() {
        let paths = ["*.rs", "-n"].map(RepoPath::from);
        let add = GitArgs::new("add").option("-A").paths(&paths);
        assert_eq!(
            words(&add),
            ["add", "-A", "--pathspec-from-file=-", "--pathspec-file-nul"]
        );
        assert_eq!(
            add.input_bytes(),
            Some(&b":(literal)*.rs\0:(literal)-n\0"[..])
        );
        let diff = GitArgs::new("diff").option("-z").paths(&paths);
        assert_eq!(
            words(&diff),
            ["diff", "-z", "--", ":(literal)*.rs", ":(literal)-n"]
        );
        assert_eq!(diff.input_bytes(), None);
        let blame = GitArgs::new("blame").file(&"-n".into());
        assert_eq!(words(&blame), ["blame", "--", "-n"]);
        let index = GitArgs::new("update-index").names_in_input(&paths);
        assert_eq!(words(&index), ["update-index", "-z", "--stdin"]);
        assert_eq!(index.input_bytes(), Some(&b"*.rs\0-n\0"[..]));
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

    #[test]
    fn common_options_stand_before_the_command() {
        let status = GitArgs::new("status")
            .option("-z")
            .common_option("--no-optional-locks")
            .setting("a.b=c");
        let status = status.with_settings(&["user.name=t", "user.email=e"]);
        assert_eq!(
            words(&status),
            [
                "-c",
                "user.name=t",
                "-c",
                "user.email=e",
                "--no-optional-locks",
                "-c",
                "a.b=c",
                "status",
                "-z"
            ]
        );
    }
}
