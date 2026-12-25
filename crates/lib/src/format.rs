//! Форматирование текста: чем форматируется язык, запуск программы и разбор её ошибки. Через
//! сервер языка форматирует `Servers`, здесь только программы.

use std::{
    fs,
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use pepe_core::{Snapshot, TextPosition};

use crate::{
    infra::process::{self, LOCAL_TIMEOUT, ProcessOutput},
    lang::languages::Language,
    text::{Phrase, UiText, t},
};

/// Программа форматирования, которую редактор умеет запускать сам.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formatter {
    Rustfmt,
    Prettier,
    PhpCsFixer,
}

impl Formatter {
    pub const ALL: [Formatter; 3] = [
        Formatter::Rustfmt,
        Formatter::Prettier,
        Formatter::PhpCsFixer,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Formatter::Rustfmt => "rustfmt",
            Formatter::Prettier => "prettier",
            Formatter::PhpCsFixer => "php-cs-fixer",
        }
    }

    /// Программа, которой обычно форматируют язык `language`.
    pub fn usual(language: Language) -> Option<Self> {
        match language {
            Language::Javascript | Language::Typescript | Language::Tsx => {
                Some(Formatter::Prettier)
            }
            _ => match language.format().map(FormatSource::parse) {
                Some(FormatSource::Program(program)) => Some(program),
                _ => None,
            },
        }
    }

    /// Где программа лежит в проекте, который ставит её себе сам.
    fn project_path(self) -> Option<&'static str> {
        match self {
            Formatter::Rustfmt => None,
            Formatter::Prettier => Some("node_modules/.bin/prettier"),
            Formatter::PhpCsFixer => Some("vendor/bin/php-cs-fixer"),
        }
    }
}

/// Чем форматируется язык.
#[derive(Clone, Debug, PartialEq)]
pub enum FormatSource {
    Server,
    Program(Formatter),
    /// Своя команда: читает текст из stdin и пишет в stdout. Вместо `{file}` подставляется путь
    /// файла.
    Command(String),
    Off,
}

impl FormatSource {
    /// Разбирает значение настройки `format.<язык>`: `server`, `off`, имя программы или команда.
    pub fn parse(value: &str) -> Self {
        let program = |program: &Formatter| program.name() == value;
        match value {
            "server" => FormatSource::Server,
            "off" | "" => FormatSource::Off,
            _ => (Formatter::ALL.into_iter().find(program)).map_or_else(
                || FormatSource::Command(value.to_owned()),
                FormatSource::Program,
            ),
        }
    }

    /// Имя программы или команды для показа; у сервера и выключенного имени нет.
    pub fn program_name(&self) -> Option<&str> {
        match self {
            FormatSource::Program(program) => Some(program.name()),
            FormatSource::Command(command) => {
                let program = command.split_whitespace().next().unwrap_or_default();

                Some(program.rsplit('/').next().unwrap_or(program))
            }
            FormatSource::Server | FormatSource::Off => None,
        }
    }

    /// Форматирует ли программа часть файла языка `language`. Своя команда получает текст целиком.
    pub fn formats_ranges(&self, language: Language) -> bool {
        let prettier_languages = [
            Language::Javascript,
            Language::Typescript,
            Language::Tsx,
            Language::Json,
            Language::Graphql,
        ];

        *self == FormatSource::Program(Formatter::Prettier)
            && prettier_languages.contains(&language)
    }
}

/// Настройка форматирования языка.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FormatSetting {
    /// `None` - как принято в языке.
    pub source: Option<FormatSource>,
    pub on_save: bool,
}

impl FormatSetting {
    /// Чем форматируется язык `language`; `None` - нечем.
    pub fn source_for(&self, language: Language) -> Option<FormatSource> {
        (self.source.clone()).or_else(|| language.format().map(FormatSource::parse))
    }
}

/// Что отформатировать программой.
#[derive(Clone, Debug)]
pub struct FormatJob {
    pub source: FormatSource,
    pub root: Option<PathBuf>,
    pub text: Snapshot,
    /// Строки, если программа форматирует часть файла.
    pub lines: Option<Range<usize>>,
}

/// Почему текст не отформатирован.
#[derive(Clone, Debug, PartialEq)]
pub struct FormatError {
    pub message: String,
    /// Строка текста, на которую указала программа.
    pub line: Option<usize>,
    /// Весь вывод программы.
    pub output: String,
}

impl From<String> for FormatError {
    fn from(message: String) -> Self {
        FormatError {
            message,
            line: None,
            output: String::new(),
        }
    }
}

/// Число в начале `text`.
fn leading_number(text: &str) -> Option<usize> {
    let end = text
        .find(|char: char| !char.is_ascii_digit())
        .unwrap_or(text.len());

    text[..end].parse().ok()
}

/// Строка, которую называет вывод программы: `on line 38`, `<stdin>:38:5` или `(38:5)`.
fn line_of(output: &str) -> Option<usize> {
    let number_after = |mark: &str| leading_number(output.split_once(mark)?.1);
    let in_brackets = || {
        output.split('(').skip(1).find_map(|text| {
            let (line, rest) = text.split_once(':')?;
            let column = rest.split_once(')')?.0;

            column.parse::<usize>().ok()?;
            line.parse().ok()
        })
    };
    let number = number_after(" on line ")
        .or_else(|| number_after("<stdin>:"))
        .or_else(in_brackets)?;

    number.checked_sub(1)
}

/// Главное в выводе программы: сама ошибка без её рода и места.
fn message_of(output: &str) -> &str {
    let lines = || {
        output
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
    };
    let named_error = lines().find_map(|line| Some(line.split_once("rror: ")?.1));
    let message = named_error.or_else(|| lines().next()).unwrap_or_default();
    let message = message.split(" on line ").next().unwrap_or(message);
    let without_place = message
        .rsplit_once(" (")
        .filter(|(_, place)| place.ends_with(')') && leading_number(place).is_some());

    without_place.map_or(message, |(message, _)| message)
}

fn error_of(output: &ProcessOutput) -> FormatError {
    let text = match output.error_output.trim().is_empty() {
        true => &output.output,
        false => &output.error_output,
    };
    let message = match (message_of(text), output.code) {
        ("", Some(code)) => Phrase::ExitCode(code).to_string(),
        ("", None) => t(UiText::ProcessKilled).to_owned(),
        (message, _) => message.to_owned(),
    };

    FormatError {
        message,
        line: line_of(text),
        output: text.trim_end().to_owned(),
    }
}

/// Каталоги от каталога файла `path` до корня проекта `root`; без проекта - только первый.
fn directories<'a>(path: &'a Path, root: Option<&'a Path>) -> impl Iterator<Item = &'a Path> {
    let own_dir = path.parent();
    let is_inside = move |directory: &&Path| match root {
        Some(root) if path.starts_with(root) => directory.starts_with(root),
        _ => Some(*directory) == own_dir,
    };

    path.ancestors().skip(1).take_while(is_inside)
}

/// Программа из проекта, а без неё - из PATH.
fn located(program: Formatter, job: &FormatJob, home: &Path) -> Result<PathBuf, FormatError> {
    let in_project = program.project_path().and_then(|relative| {
        let directories = directories(job.text.path(), job.root.as_deref());

        directories
            .map(|directory| directory.join(relative))
            .find(|path| crate::platform::is_executable(path))
    });

    in_project
        .or_else(|| process::tool(program.name(), home))
        .ok_or_else(|| Phrase::NoProgram(&program.name()).to_string().into())
}

/// Выпуск Rust из `Cargo.toml` проекта: по нему rustfmt разбирает текст.
fn rust_edition(job: &FormatJob) -> String {
    let edition = |manifest: String| {
        let line = manifest
            .lines()
            .find(|line| line.trim_start().starts_with("edition"))?;

        // У `edition.workspace = true` значение стоит в манифесте выше.
        Some(line.split('"').nth(1)?.to_owned())
    };
    let mut manifests = directories(job.text.path(), job.root.as_deref())
        .filter_map(|directory| fs::read_to_string(directory.join("Cargo.toml")).ok());

    manifests.find_map(edition).unwrap_or_else(|| "2021".into())
}

/// Сколько единиц UTF-16 стоит перед строкой `line` текста.
fn utf16_offset(text: &Snapshot, line: usize) -> usize {
    let text_before = text.text_of_lines(0..line, usize::MAX, false);

    text_before.encode_utf16().count()
}

/// Имена файлов с правилами php-cs-fixer.
const PHP_RULES: [&str; 2] = [".php-cs-fixer.php", ".php-cs-fixer.dist.php"];

/// Каталог, который исчезает вместе с копией текста.
struct CopyDirectory(PathBuf);

impl CopyDirectory {
    fn create() -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("pepe-format-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        crate::platform::create_private_dir(&path)?;

        Ok(CopyDirectory(path))
    }
}

impl Drop for CopyDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Форматирует копию текста: php-cs-fixer правит файл на месте. Имя у копии прежнее, потому что на
/// него смотрят правила.
fn fix_php(program: &Path, job: &FormatJob, text: &str) -> Result<String, FormatError> {
    let to_format_error = |error: std::io::Error| FormatError::from(error.to_string());
    let path = job.text.path();
    let directory = CopyDirectory::create().map_err(to_format_error)?;
    let copy = directory.0.join(path.file_name().unwrap_or_default());
    fs::write(&copy, text).map_err(to_format_error)?;
    let mut directories_up = directories(path, job.root.as_deref());
    let rules_directory = directories_up
        .find(|directory| PHP_RULES.iter().any(|name| directory.join(name).is_file()));
    let arguments = [
        "fix".as_ref(),
        "--no-interaction".as_ref(),
        "--no-ansi".as_ref(),
        "--using-cache=no".as_ref(),
        "--show-progress=none".as_ref(),
        "-vv".as_ref(),
        copy.as_os_str(),
    ];
    let current = rules_directory.or(job.root.as_deref()).or(path.parent());
    let result = process::run(program, &arguments, current, None, LOCAL_TIMEOUT)?;
    // Файл с синтаксической ошибкой программа пропускает и выходит без ошибки.
    if !result.success || result.error_output.contains("not fixed due to errors") {
        return Err(error_of(&result));
    }

    fs::read_to_string(&copy).map_err(to_format_error)
}

/// Форматирует текст программой; `home` - домашний каталог. Возвращает новый текст целиком.
/// Вызывать не из UI-потока.
pub fn format(job: &FormatJob, home: &Path) -> Result<String, FormatError> {
    let path = job.text.path();
    let text = job.text.text();
    let run = |program: &Path, arguments: &[String]| {
        let result = process::run(
            program,
            arguments,
            path.parent(),
            Some(&text),
            LOCAL_TIMEOUT,
        )?;

        match result.success {
            true => Ok(result.output),
            false => Err(error_of(&result)),
        }
    };
    match &job.source {
        FormatSource::Program(formatter) => {
            let program = located(*formatter, job, home)?;
            match formatter {
                Formatter::Rustfmt => {
                    let arguments = ["--emit", "stdout", "--edition", &rust_edition(job)];

                    run(&program, &arguments.map(str::to_owned))
                }
                Formatter::Prettier => {
                    let mut arguments =
                        vec!["--stdin-filepath".to_owned(), path.display().to_string()];
                    if let Some(lines) = &job.lines {
                        let (start, end) = (
                            utf16_offset(&job.text, lines.start),
                            utf16_offset(&job.text, lines.end),
                        );
                        arguments.push(format!("--range-start={start}"));
                        arguments.push(format!("--range-end={end}"));
                    }

                    run(&program, &arguments)
                }
                Formatter::PhpCsFixer => fix_php(&program, job, &text),
            }
        }
        FormatSource::Command(command) => {
            let command = crate::infra::dirs::expand_home_in_shell(command, home);
            let file = process::quoted(&path.display().to_string());
            let command = command.replace("{file}", &file);

            run(Path::new("sh"), &["-c".to_owned(), command])
        }
        FormatSource::Server | FormatSource::Off => Ok(text.clone()),
    }
}

/// Текст `text` после правок `edits`; места - в единицах UTF-16, как их называет сервер языка.
pub fn with_edits(text: &Snapshot, edits: &[(TextPosition, TextPosition, String)]) -> String {
    let content = text.text();
    let mut line_starts = Vec::with_capacity(text.line_count());
    let mut start = 0;
    for line in 0..text.line_count() {
        line_starts.push(start);
        start += text.text_of_lines(line..line + 1, usize::MAX, false).len();
    }
    let byte_of = |position: TextPosition| {
        let Some(&line_start) = line_starts.get(position.line) else {
            return content.len();
        };
        let line = text.line(position.line);
        let mut units = 0;
        let column = line.char_indices().find(|(_, char)| {
            let is_reached = units >= position.column;
            units += char.len_utf16();

            is_reached
        });

        line_start + column.map_or(line.len(), |(byte, _)| byte)
    };
    // Вставки в одно место идут в том порядке, в каком их прислали.
    let mut sorted_edits: Vec<_> = (edits.iter())
        .map(|(start, end, new)| (byte_of(*start), byte_of(*end), new))
        .collect();
    sorted_edits.sort_by_key(|(start, ..)| *start);
    let (mut formatted, mut copied_end) = (String::with_capacity(content.len()), 0);
    for (start, end, new) in sorted_edits {
        formatted.push_str(content.get(copied_end..start).unwrap_or_default());
        formatted.push_str(new);
        copied_end = end.max(copied_end);
    }
    formatted.push_str(&content[copied_end..]);

    formatted
}

#[cfg(test)]
mod tests {
    use pepe_core::Buffer;

    use super::*;
    use crate::{infra::util::TempDir, platform::set_mode};

    fn job(root: &Path, name: &str, text: &str, source: FormatSource) -> FormatJob {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();

        FormatJob {
            source,
            root: Some(root.to_owned()),
            text: Buffer::decoded(&path, text.as_bytes(), None).snapshot(),
            lines: None,
        }
    }

    /// Кладёт в `path` программу-сценарий.
    fn script(path: &Path, code: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("#!/bin/sh\n{code}\n")).unwrap();
        set_mode(path, 0o755).unwrap();
    }

    #[test]
    fn setting_names_the_server_a_program_or_a_command() {
        for (value, source, name) in [
            ("server", FormatSource::Server, None),
            ("off", FormatSource::Off, None),
            (
                "prettier",
                FormatSource::Program(Formatter::Prettier),
                Some("prettier"),
            ),
            (
                "~/bin/sqlfmt --dialect pg",
                FormatSource::Command("~/bin/sqlfmt --dialect pg".into()),
                Some("sqlfmt"),
            ),
        ] {
            assert_eq!(FormatSource::parse(value), source);
            assert_eq!(source.program_name(), name);
        }
        let default = FormatSetting::default();
        let rustfmt = Some(FormatSource::Program(Formatter::Rustfmt));
        assert_eq!(default.source_for(Language::Rust), rustfmt);
        assert_eq!(default.source_for(Language::Sql), None);
    }

    #[test]
    fn errors_of_the_programs_name_the_line_and_the_reason() {
        let cases = [
            (
                "error: mismatched closing delimiter: `}`\n --> <stdin>:2:13\n  |\n",
                "mismatched closing delimiter: `}`",
                Some(1),
            ),
            (
                "[error] x.js: SyntaxError: Unexpected token, expected \",\" (1:13)\n[error] > 1 |",
                "Unexpected token, expected \",\"",
                Some(0),
            ),
            (
                "Loaded config default.\n\nFiles that were not fixed due to errors reported during \
                 linting before fixing:\n   1) /a.php\n\n  [LintingException]\n  Parse error: syntax \
                 error, unexpected token \";\", expecting \")\" on line 38.\n",
                "syntax error, unexpected token \";\", expecting \")\"",
                Some(37),
            ),
            (
                "sqlfmt: не найдено (см. справку)\n",
                "sqlfmt: не найдено (см. справку)",
                None,
            ),
        ];
        for (output, message, line) in cases {
            assert_eq!((message_of(output), line_of(output)), (message, line));
        }
    }

    #[test]
    fn program_of_the_project_is_preferred_and_a_missing_one_is_named() {
        let root = TempDir::new("format-project");
        let source = FormatSource::Program(Formatter::Prettier);
        let job = job(&root, "web/src/a.css", "a{}", source);
        script(
            &root.join("web/node_modules/.bin/prettier"),
            "echo \"$2\"; cat",
        );
        let formatted = format(&job, &root).unwrap();
        let path = root.join("web/src/a.css").display().to_string();
        assert_eq!(formatted, format!("{path}\na{{}}"));
        let outside_job = FormatJob {
            root: Some(root.join("web/src")),
            ..job
        };
        // Программа из PATH машины тестов бывает и найдена, но программа выше корня - никогда.
        if let Ok(formatted) = format(&outside_job, &root) {
            assert!(!formatted.contains(&path));
        }
    }

    #[test]
    fn part_of_a_file_is_named_in_utf16_units() {
        let root = TempDir::new("format-range");
        script(&root.join("node_modules/.bin/prettier"), "echo \"$3 $4\"");
        let source = FormatSource::Program(Formatter::Prettier);
        assert!(source.formats_ranges(Language::Tsx) && !source.formats_ranges(Language::Css));
        let job = FormatJob {
            lines: Some(1..2),
            ..job(&root, "a.js", "😀\nбв\nг\n", source)
        };
        let formatted = format(&job, &root).unwrap();
        assert_eq!(formatted, "--range-start=3 --range-end=6\n");
    }

    #[test]
    fn php_is_fixed_in_a_copy_with_the_same_name() {
        let root = TempDir::new("format-php");
        fs::write(root.join(PHP_RULES[1]), "").unwrap();
        let program = root.join("vendor/bin/php-cs-fixer");
        script(
            &program,
            "for copy; do :; done\nls -a > ls.txt\n(basename \"$copy\"; cat \"$copy\") > \"$copy.new\" && mv \"$copy.new\" \"$copy\"",
        );
        let source = FormatSource::Program(Formatter::PhpCsFixer);
        let job = job(&root, "app/Foo.php", "<?php\n", source);
        assert_eq!(format(&job, &root).unwrap(), "Foo.php\n<?php\n");
        let listing = fs::read_to_string(root.join("ls.txt")).unwrap();
        assert!(listing.contains(PHP_RULES[1]), "правила рядом: {listing}");
        script(
            &program,
            "echo 'Files that were not fixed due to errors' >&2\necho 'Parse error: x on line 3.' >&2",
        );
        let error = format(&job, &root).unwrap_err();
        assert_eq!((&*error.message, error.line), ("x", Some(2)));
        assert!(error.output.starts_with("Files that"));
    }

    #[test]
    fn own_command_reads_the_text_and_its_failure_is_told() {
        let root = TempDir::new("format-command");
        let command = |command: &str| {
            let source = FormatSource::Command(command.into());

            format(&job(&root, "имя с пробелом.sql", "a", source), &root)
        };
        assert_eq!(command("tr a b"), Ok("b".into()));
        let path = root.join("имя с пробелом.sql").display().to_string();
        assert_eq!(command("printf %s {file}"), Ok(path));
        let error = command("echo плохо >&2; exit 3").unwrap_err();
        assert_eq!((&*error.message, &*error.output), ("плохо", "плохо"));
        let silent = command("exit 3").unwrap_err();
        assert_eq!(silent.message, Phrase::ExitCode(3).to_string());
    }

    #[test]
    fn edits_of_the_server_are_counted_in_utf16_units() {
        let text = Buffer::decoded(Path::new("a"), "😀 b\r\nв\n".as_bytes(), None).snapshot();
        let place = |line, column| TextPosition { line, column };
        let edits = [
            (place(1, 0), place(1, 1), "г".to_owned()),
            (place(0, 2), place(0, 3), "--".to_owned()),
            (place(0, 4), place(0, 4), "1".to_owned()),
            (place(0, 4), place(0, 4), "2".to_owned()),
            (place(9, 0), place(9, 0), "конец".to_owned()),
        ];
        assert_eq!(with_edits(&text, &edits), "😀--b12\r\nг\nконец");
        assert_eq!(with_edits(&text, &[]), text.text());
    }

    #[test]
    fn edition_is_read_from_the_nearest_manifest_that_names_it() {
        let root = TempDir::new("format-edition");
        let source = FormatSource::Program(Formatter::Rustfmt);
        let job = job(&root, "crates/a/src/lib.rs", "", source);
        assert_eq!(rust_edition(&job), "2021");
        fs::write(
            root.join("Cargo.toml"),
            "[workspace.package]\nedition = \"2024\"\n",
        )
        .unwrap();
        fs::write(
            root.join("crates/a/Cargo.toml"),
            "[package]\nedition.workspace = true\n",
        )
        .unwrap();
        assert_eq!(rust_edition(&job), "2024");
    }

    /// rustfmt есть везде, где собирают редактор.
    #[test]
    fn rustfmt_formats_and_names_the_broken_line() {
        let root = TempDir::new("format-rustfmt");
        let home = crate::platform::home().unwrap_or_default();
        let source = FormatSource::Program(Formatter::Rustfmt);
        let formatted = format(&job(&root, "a.rs", "fn  a( ){}\n", source.clone()), &home);
        assert_eq!(formatted, Ok("fn a() {}\n".into()));
        let error = format(&job(&root, "a.rs", "fn a() {\n    (1;\n}\n", source), &home);
        assert_eq!(error.unwrap_err().line, Some(1));
    }
}
