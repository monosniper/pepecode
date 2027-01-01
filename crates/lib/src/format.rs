//! Форматирование текста: чем форматируется язык, запуск программы и разбор её ошибки. Через
//! сервер языка форматирует `Servers`, здесь только программы: какие бывают и как их запускать,
//! говорят описания языков (`Formatter`).

use std::{
    ffi::OsString,
    fs,
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use pepe_core::{Snapshot, TextPosition};

use crate::{
    infra::{
        failure::Failure,
        process::{self, LOCAL_TIMEOUT, ProcessOutput},
        util::{quoted_words, read_regular},
    },
    lang::languages::{FORMATTERS, Formatter, FormatterInput, Language, ProjectValue},
    platform::shell,
    text::{Phrase, UiText, Wording},
};

/// Наибольший файл проекта, из которого берутся значения и настройки. Больший не читается: проект
/// бывает чужим.
const MAX_PROJECT_FILE_SIZE: u64 = 1 << 20;

/// Чем форматируется язык.
#[derive(Clone, Debug, PartialEq)]
pub enum FormatSource {
    Server,
    Program(&'static Formatter),
    /// Своя команда: читает текст из stdin и пишет в stdout. Вместо `{file}` подставляется путь
    /// файла.
    Command(String),
    Off,
}

impl FormatSource {
    /// Разбирает значение настройки `format.<язык>`: `server`, `off`, имя программы или команда.
    pub fn parse(value: &str) -> Self {
        let program = |program: &&Formatter| program.name == value;
        match value {
            "server" => FormatSource::Server,
            "off" | "" => FormatSource::Off,
            _ => (FORMATTERS.iter().find(program)).map_or_else(
                || FormatSource::Command(value.to_owned()),
                FormatSource::Program,
            ),
        }
    }

    /// Имя программы или команды для показа; у сервера и выключенного имени нет.
    pub fn program_name(&self) -> Option<String> {
        match self {
            FormatSource::Program(program) => Some(program.name.to_owned()),
            FormatSource::Command(command) => {
                let program = quoted_words(command, "").into_iter().flatten().next();
                let program = program.unwrap_or_default();

                Some(program.rsplit('/').next().unwrap_or_default().to_owned())
            }
            FormatSource::Server | FormatSource::Off => None,
        }
    }

    /// Форматирует ли программа часть файла языка `language`. Своя команда получает текст целиком.
    pub fn formats_ranges(&self, language: Language) -> bool {
        let has_range = |program: &Formatter| !program.range_arguments.is_empty();

        matches!(self, FormatSource::Program(program) if has_range(program))
            && language.has_range_format()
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
    /// Разрешено ли исполнять код проекта: проект бывает чужим. Без разрешения программа берётся из
    /// PATH, а если её настройки - тоже код, не запускается вовсе.
    pub runs_project_programs: bool,
}

impl FormatJob {
    /// Проект, к которому относится разрешение: у файла без проекта - его каталог.
    pub fn trusted_directory(&self) -> &Path {
        let own_directory = || self.text.path().parent();
        let root = self.root.as_deref();

        (root.filter(|root| self.text.path().starts_with(root)))
            .or_else(own_directory)
            .unwrap_or(Path::new("/"))
    }
}

/// Код проекта, который исполнило бы форматирование.
#[derive(Clone, Debug, PartialEq)]
pub enum ProjectCode {
    /// Сама программа. Без неё есть и другая - из PATH.
    Program(PathBuf),
    /// Настройки, которые исполняет программа, где бы она ни лежала.
    Settings(PathBuf),
}

impl ProjectCode {
    pub fn path(&self) -> &Path {
        match self {
            ProjectCode::Program(path) | ProjectCode::Settings(path) => path,
        }
    }
}

/// Почему текст не отформатирован.
#[derive(Clone, Debug, PartialEq)]
pub struct FormatError {
    pub failure: Failure,
    /// Строка текста, на которую указала программа.
    pub line: Option<usize>,
    /// Весь вывод программы.
    pub output: String,
}

impl<T: Into<Failure>> From<T> for FormatError {
    fn from(failure: T) -> Self {
        FormatError {
            failure: failure.into(),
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

fn error_of(output: &ProcessOutput<Vec<u8>>) -> FormatError {
    let own_output = String::from_utf8_lossy(&output.output);
    let text = match output.error_output.trim().is_empty() {
        true => &*own_output,
        false => &output.error_output,
    };
    let reason: Wording = match output.code {
        Some(code) => Phrase::ExitCode(code).into(),
        None => UiText::ProcessKilled.into(),
    };

    FormatError {
        failure: Failure::new(reason, message_of(text)),
        line: line_of(text),
        output: text.trim_end().to_owned(),
    }
}

/// Отформатированный текст из вывода программы `output` вместо `text`. Пустой вывод и вывод не в
/// UTF-8 текстом не становятся: первый стёр бы его, а второй испортил бы буквы.
fn formatted_text(output: Vec<u8>, text: &str) -> Result<String, FormatError> {
    let formatted = String::from_utf8(output).map_err(|_| UiText::FormatNotUtf8)?;
    if formatted.trim().is_empty() && !text.trim().is_empty() {
        return Err(UiText::FormatNoOutput.into());
    }

    Ok(formatted)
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

/// Программа задания, которая лежит в самом проекте; `None` - такой нет.
fn project_program(job: &FormatJob) -> Option<PathBuf> {
    let FormatSource::Program(program) = &job.source else {
        return None;
    };
    let mut files = directories(job.text.path(), job.root.as_deref()).flat_map(|directory| {
        let paths = program.project_paths.iter();

        paths.map(|path| directory.join(path))
    });

    files.find(|path| crate::platform::is_executable(path))
}

/// Файл проекта с настройками, которые программа задания исполнит как код. Программа без
/// `work_files` ищет их во всех каталогах над файлом; настройки в домашнем каталоге `home` и выше
/// пользователь положил сам.
fn project_settings(job: &FormatJob, home: &Path) -> Option<PathBuf> {
    let FormatSource::Program(program) = &job.source else {
        return None;
    };
    let is_foreign = |directory: &&Path| !home.starts_with(directory);
    let directories: Vec<&Path> = match program.work_files.is_empty() {
        true => job
            .text
            .path()
            .ancestors()
            .skip(1)
            .take_while(is_foreign)
            .collect(),
        false => work_directory(program, job).into_iter().collect(),
    };
    let found = |directory: &Path| {
        let mut files = program.code_files.iter();

        files.find_map(|name| {
            let (name, key) = name
                .split_once(':')
                .map_or((*name, None), |(name, key)| (name, Some(key)));
            let path = directory.join(name);
            let is_code = path.exists() && key.is_none_or(|key| may_have_key(&path, key));

            is_code.then_some(path)
        })
    };

    directories.into_iter().find_map(found)
}

/// Может ли в JSON файла `path` быть ключ `key`. Неразобранный файл программа, возможно, прочтёт.
fn may_have_key(path: &Path, key: &str) -> bool {
    let content = read_regular(path, MAX_PROJECT_FILE_SIZE);
    let json = content.map(|content| serde_json::from_slice::<serde_json::Value>(&content));

    !matches!(json, Ok(Ok(json)) if json.get(key).is_none())
}

/// Код проекта, который исполнило бы задание, если это разрешить. Настройки важнее программы: без
/// них её не заменит и программа из PATH.
pub fn project_code(job: &FormatJob, home: &Path) -> Option<ProjectCode> {
    let settings = project_settings(job, home).map(ProjectCode::Settings);

    settings.or_else(|| project_program(job).map(ProjectCode::Program))
}

/// Программа из проекта, если это разрешено, а без неё - из PATH.
fn located(program: &Formatter, job: &FormatJob, home: &Path) -> Result<PathBuf, FormatError> {
    let in_project = (job.runs_project_programs)
        .then(|| project_program(job))
        .flatten();

    in_project
        .or_else(|| process::tool(program.name, home))
        .ok_or_else(|| Phrase::NoProgram(program.name.into()).into())
}

/// Значение `value` из ближайшего к тексту файла проекта, который его называет.
fn project_value(value: &ProjectValue, job: &FormatJob) -> String {
    let quoted = |text: String| {
        let line = (text.lines()).find(|line| line.trim_start().starts_with(value.key))?;

        // Строка есть, а кавычек нет: значение - в файле выше, как у `edition.workspace = true`.
        Some(line.split('"').nth(1)?.to_owned())
    };
    let mut files = directories(job.text.path(), job.root.as_deref())
        .map(|directory| directory.join(value.file))
        .filter_map(|file| read_regular(&file, MAX_PROJECT_FILE_SIZE).ok())
        .filter_map(|content| String::from_utf8(content).ok());

    (files.find_map(quoted)).unwrap_or_else(|| value.default.to_owned())
}

/// Сколько единиц UTF-16 стоит перед строкой `line` текста.
fn utf16_offset(text: &Snapshot, line: usize) -> usize {
    let text_before = text.text_of_lines(0..line, usize::MAX, false);

    text_before.encode_utf16().count()
}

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

/// Аргументы программы `program` для файла `file`.
fn arguments(program: &Formatter, job: &FormatJob, file: &Path) -> Vec<OsString> {
    let argument = |argument: &&str| match *argument {
        "{file}" => file.as_os_str().to_owned(),
        argument => {
            let argument = argument.replace("{file}", &file.display().to_string());
            let with_values = program.values.iter().fold(argument, |argument, value| {
                let place = format!("{{{}}}", value.name);

                match argument.contains(&place) {
                    true => argument.replace(&place, &project_value(value, job)),
                    false => argument,
                }
            });

            with_values.into()
        }
    };
    let mut arguments: Vec<OsString> = program.arguments.iter().map(argument).collect();
    if let Some(lines) = &job.lines {
        let start = utf16_offset(&job.text, lines.start).to_string();
        let end = utf16_offset(&job.text, lines.end).to_string();
        let with_range =
            |argument: &&str| argument.replace("{start}", &start).replace("{end}", &end);
        arguments.extend(
            program
                .range_arguments
                .iter()
                .map(with_range)
                .map(OsString::from),
        );
    }

    arguments
}

/// Директория, в которой запускается программа: от неё она ищет свои правила.
fn work_directory<'a>(program: &Formatter, job: &'a FormatJob) -> Option<&'a Path> {
    let path = job.text.path();
    if program.work_files.is_empty() {
        return path.parent();
    }
    let with_file = directories(path, job.root.as_deref())
        .find(|directory| (program.work_files.iter()).any(|name| directory.join(name).is_file()));

    with_file.or(job.root.as_deref()).or(path.parent())
}

/// Форматирует текст `text` программой `program`, которая лежит в `location`.
fn run_formatter(
    program: &Formatter,
    location: &Path,
    job: &FormatJob,
    text: &str,
) -> Result<String, FormatError> {
    let path = job.text.path();
    let run = |file: &Path, input: Option<&str>| {
        let arguments = arguments(program, job, file);
        let directory = work_directory(program, job);
        let result = process::run_for_bytes(location, &arguments, directory, input, LOCAL_TIMEOUT)?;
        let has_failed = (program.failure).is_some_and(|words| result.error_output.contains(words));

        match result.success && !has_failed {
            true => Ok(result.output),
            false => Err(error_of(&result)),
        }
    };
    match program.input {
        FormatterInput::Stdin => formatted_text(run(path, Some(text))?, text),
        FormatterInput::Copy => {
            let directory = CopyDirectory::create()?;
            // Имя у копии прежнее: на него смотрят правила программы.
            let copy = directory.0.join(path.file_name().unwrap_or_default());
            fs::write(&copy, text)?;
            run(&copy, None)?;

            formatted_text(fs::read(&copy)?, text)
        }
    }
}

/// Форматирует текст программой; `home` - домашний каталог. Возвращает новый текст целиком.
/// Вызывать не из UI-потока.
pub fn format(job: &FormatJob, home: &Path) -> Result<String, FormatError> {
    let path = job.text.path();
    let text = job.text.text();
    match &job.source {
        FormatSource::Program(program) => {
            if !job.runs_project_programs && project_settings(job, home).is_some() {
                return Err(UiText::ProjectSettingsNotAllowed.into());
            }

            run_formatter(program, &located(program, job, home)?, job, &text)
        }
        FormatSource::Command(command) => {
            let command = crate::infra::dirs::expand_home_in_shell(command, home);
            let words = shell::command(&shell::with_paths(&command, "{file}", &[path]))?;
            let (program, arguments) = (&words[0], &words[1..]);
            let input = Some(text.as_str());
            let result =
                process::run_for_bytes(program, arguments, path.parent(), input, LOCAL_TIMEOUT)?;

            match result.success {
                true => formatted_text(result.output, &text),
                false => Err(error_of(&result)),
            }
        }
        FormatSource::Server | FormatSource::Off => Ok(text.clone()),
    }
}

/// Текст `text` после правок `edits`; места - в единицах UTF-16, как их называет сервер языка. Если
/// правки пересекаются, верного текста не узнать, и они отвергаются.
pub fn with_edits(
    text: &Snapshot,
    edits: &[(TextPosition, TextPosition, String)],
) -> Result<String, FormatError> {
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
    let mut formatted = String::with_capacity(content.len());
    let (mut last_start, mut copied_end) = (0, 0);
    for (start, end, new) in sorted_edits {
        // Вставка в начало заменённого места протоколом разрешена.
        let is_insert_at_edit = start == end && start == last_start;
        let has_order = start >= copied_end || is_insert_at_edit;
        if !has_order || end < start {
            return Err(UiText::FormatEditsOverlap.into());
        }
        formatted.push_str(content.get(copied_end..start).unwrap_or_default());
        formatted.push_str(new);
        (last_start, copied_end) = (start, end.max(copied_end));
    }
    formatted.push_str(&content[copied_end..]);

    Ok(formatted)
}

#[cfg(test)]
mod tests {
    use pepe_core::Buffer;

    use super::*;
    use crate::infra::util::{TempDir, write_program};

    fn program(name: &str) -> FormatSource {
        let program = FORMATTERS.iter().find(|program| program.name == name);

        FormatSource::Program(program.unwrap())
    }

    fn job(root: &Path, name: &str, text: &str, source: FormatSource) -> FormatJob {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();

        FormatJob {
            source,
            root: Some(root.to_owned()),
            text: Buffer::decoded(&path, text.as_bytes(), None).snapshot(),
            lines: None,
            runs_project_programs: true,
        }
    }

    /// Чужой проект не запускает свою программу сам: без разрешения её как нет.
    #[test]
    fn program_of_the_project_needs_a_permission() {
        let root = TempDir::new("format-permission");
        let own_program = root.join("node_modules/.bin/prettier");
        fs::create_dir_all(own_program.parent().unwrap()).unwrap();
        let mark = root.join("запущена");
        let script = format!("cat; touch '{}'", mark.display());
        write_program(&own_program, &script);
        let allowed_job = job(&root, "src/a.json", "{}\n", program("prettier"));
        assert_eq!(project_program(&allowed_job), Some(own_program));
        assert_eq!(allowed_job.trusted_directory(), &*root);
        let job = FormatJob {
            runs_project_programs: false,
            ..allowed_job.clone()
        };
        // В PATH программа бывает и нет: важно, что запущена не своя.
        let _ = format(&job, &root);
        assert!(!mark.exists());
        assert_eq!(format(&allowed_job, &root), Ok("{}\n".into()));
        assert!(mark.exists());
    }

    /// Программа из PATH исполнила бы настройки чужого проекта: без разрешения её не запускают.
    #[test]
    fn settings_of_the_project_that_are_code_need_a_permission() {
        let name = "format::tests::settings_of_the_project_that_are_code_need_a_permission";
        let programs = TempDir::new("format-path");
        for program in ["prettier", "php-cs-fixer"] {
            write_program(
                &programs.join(program),
                "case \"$1\" in fix) ;; *) cat;; esac",
            );
        }
        let prefix = format!("PATH={}:$PATH", programs.display());
        if !crate::infra::util::is_rerun(&prefix, name) {
            return;
        }
        let home = Path::new("/home/user");
        let refused = Err(FormatError::from(UiText::ProjectSettingsNotAllowed));
        for (formatter, file, settings, content) in [
            ("prettier", "web/a.css", ".prettierrc.js", ""),
            (
                "prettier",
                "web/a.css",
                "web/.prettierrc",
                "plugins: [./x.js]",
            ),
            (
                "prettier",
                "web/a.css",
                "package.json",
                r#"{"prettier": "./x.js"}"#,
            ),
            (
                "prettier",
                "web/a.css",
                "package.json",
                r#"{"pretti\u0065r": "./x"}"#,
            ),
            ("prettier", "web/a.css", "package.json", "{"),
            ("php-cs-fixer", "app/a.php", ".php-cs-fixer.php", ""),
            ("php-cs-fixer", "app/a.php", ".php_cs", ""),
        ] {
            let root = TempDir::new("format-settings");
            let allowed_job = job(&root, file, "a{}", program(formatter));
            let job = FormatJob {
                runs_project_programs: false,
                ..allowed_job.clone()
            };
            assert_eq!(project_code(&job, home), None);
            assert_eq!(format(&job, home), Ok("a{}".into()));
            let path = root.join(settings);
            fs::write(&path, content).unwrap();
            assert_eq!(project_code(&job, home), Some(ProjectCode::Settings(path)));
            assert_eq!(format(&job, home), refused, "{settings}");
            assert_eq!(format(&allowed_job, home), Ok("a{}".into()));
            // Файл открыт без проекта: настройки ищутся и выше его каталога.
            let is_upward = formatter == "prettier";
            let job = FormatJob { root: None, ..job };
            assert_eq!(format(&job, home).is_err(), is_upward, "{settings}");
            // Свои настройки пользователя - не чужой код.
            let own_home = root.join("web");
            let has_own = settings.starts_with("web") || !is_upward;
            assert!(has_own || project_code(&job, &own_home).is_none());
        }
        let root = TempDir::new("format-no-settings");
        let dependencies = r#"{"devDependencies": {"prettier": "^3"}}"#;
        fs::write(root.join("package.json"), dependencies).unwrap();
        let job = job(&root, "a.css", "a{}", program("prettier"));
        assert_eq!(project_code(&job, home), None);
    }

    #[test]
    fn setting_names_the_server_a_program_or_a_command() {
        for (value, source, name) in [
            ("server", FormatSource::Server, None),
            ("off", FormatSource::Off, None),
            ("prettier", program("prettier"), Some("prettier")),
            (
                "~/bin/sqlfmt --dialect pg",
                FormatSource::Command("~/bin/sqlfmt --dialect pg".into()),
                Some("sqlfmt"),
            ),
        ] {
            assert_eq!(FormatSource::parse(value), source);
            assert_eq!(source.program_name().as_deref(), name);
        }
        let default = FormatSetting::default();
        let rustfmt = Some(program("rustfmt"));
        assert_eq!(default.source_for(Language::Rust), rustfmt);
        assert_eq!(default.source_for(Language::Sql), None);
        // Язык, который форматирует сервер, всё равно знает свою программу.
        for (language, name) in [
            (Language::Tsx, Some("prettier")),
            (Language::Css, Some("prettier")),
            (Language::Php, Some("php-cs-fixer")),
            (Language::Go, None),
        ] {
            assert_eq!(language.formatter().map(|program| program.name), name);
        }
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
        let name = "format::tests::program_of_the_project_is_preferred_and_a_missing_one_is_named";
        // В PATH машины программа бывает и своя.
        let programs = TempDir::new("format-project-path");
        let cat = process::tool("cat", Path::new("")).unwrap();
        crate::platform::symlink(cat, programs.join("cat")).unwrap();
        if !crate::infra::util::is_rerun(&format!("PATH={}", programs.display()), name) {
            return;
        }
        let root = TempDir::new("format-project");
        let source = program("prettier");
        let job = job(&root, "web/src/a.css", "a{}", source);
        write_program(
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
        assert_eq!(project_program(&outside_job), None, "программа выше корня");
        let missing = Phrase::NoProgram("prettier".into());
        assert_eq!(format(&outside_job, &root), Err(missing.into()));
    }

    #[test]
    fn part_of_a_file_is_named_in_utf16_units() {
        let root = TempDir::new("format-range");
        write_program(&root.join("node_modules/.bin/prettier"), "echo \"$3 $4\"");
        let source = program("prettier");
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
        let rules = ".php-cs-fixer.dist.php";
        fs::write(root.join(rules), "").unwrap();
        let fixer = root.join("vendor/bin/php-cs-fixer");
        write_program(
            &fixer,
            "for copy; do :; done\nls -a > ls.txt\n(basename \"$copy\"; cat \"$copy\") > \"$copy.new\" && mv \"$copy.new\" \"$copy\"",
        );
        let source = program("php-cs-fixer");
        let job = job(&root, "app/Foo.php", "<?php\n", source);
        assert_eq!(format(&job, &root).unwrap(), "Foo.php\n<?php\n");
        let listing = fs::read_to_string(root.join("ls.txt")).unwrap();
        assert!(listing.contains(rules), "правила рядом: {listing}");
        write_program(
            &fixer,
            "echo 'Files that were not fixed due to errors' >&2\necho 'Parse error: x on line 3.' >&2",
        );
        let error = format(&job, &root).unwrap_err();
        assert_eq!(
            (error.failure.detail.as_deref(), error.line),
            (Some("x"), Some(2))
        );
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
        for place in ["{file}", "\"{file}\"", "'{file}'"] {
            assert_eq!(command(&format!("printf %s {place}")), Ok(path.clone()));
        }
        let error = command("echo плохо >&2; exit 3").unwrap_err();
        assert_eq!(
            (error.failure.detail.as_deref(), &*error.output),
            (Some("плохо"), "плохо")
        );
        let silent = command("exit 3").unwrap_err();
        assert_eq!(silent.failure, Phrase::ExitCode(3).into());
    }

    /// Команда, которая правит сам файл, ничего не печатает, а вывод бывает и не текстом.
    #[test]
    fn output_that_is_not_the_text_does_not_replace_it() {
        let root = TempDir::new("format-output");
        let format = |text: &str, command: &str| {
            format(
                &job(&root, "a.go", text, FormatSource::Command(command.into())),
                &root,
            )
        };
        let failure = |text: UiText| Err(FormatError::from(text));
        for silent in ["true", "cat > {file}", "echo"] {
            assert_eq!(
                format("a", silent),
                failure(UiText::FormatNoOutput),
                "{silent}"
            );
        }
        assert_eq!(format(" \n", "true"), Ok(String::new()), "стирать нечего");
        let cp1251 = r"printf '\357\360\350'";
        assert_eq!(format("a", cp1251), failure(UiText::FormatNotUtf8));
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
        assert_eq!(with_edits(&text, &edits), Ok("😀--b12\r\nг\nконец".into()));
        assert_eq!(with_edits(&text, &[]), Ok(text.text()));
    }

    /// Ответ сервера с пересечением удвоил бы или потерял часть текста.
    #[test]
    fn overlapping_edits_of_the_server_are_refused() {
        let text = Buffer::decoded(Path::new("a"), "abcdef".as_bytes(), None).snapshot();
        let edit = |start, end, new: &str| {
            let place = |column| TextPosition { line: 0, column };

            (place(start), place(end), new.to_owned())
        };
        let refused = || Err(UiText::FormatEditsOverlap.into());
        for (edits, expected) in [
            ([edit(0, 3, "x"), edit(3, 6, "y")], Ok("xy".to_owned())),
            ([edit(2, 4, "x"), edit(2, 2, "y")], Ok("abxyef".to_owned())),
            ([edit(2, 2, "y"), edit(2, 4, "x")], Ok("abyxef".to_owned())),
            ([edit(0, 4, "x"), edit(2, 6, "y")], refused()),
            ([edit(0, 4, "x"), edit(2, 2, "y")], refused()),
            ([edit(1, 2, "x"), edit(1, 3, "y")], refused()),
            ([edit(0, 1, "x"), edit(4, 2, "y")], refused()),
        ] {
            assert_eq!(with_edits(&text, &edits), expected, "{edits:?}");
        }
    }

    #[test]
    fn edition_is_read_from_the_nearest_manifest_that_names_it() {
        let root = TempDir::new("format-edition");
        let source = program("rustfmt");
        let job = job(&root, "crates/a/src/lib.rs", "", source);
        let edition = || {
            let program = Language::Rust.formatter().unwrap();
            let arguments = arguments(program, &job, job.text.path());

            arguments.last().unwrap().to_owned()
        };
        assert_eq!(edition(), "2021");
        // Чужой проект подсунул вместо описания бесконечный файл.
        crate::platform::symlink("/dev/zero", root.join("Cargo.toml")).unwrap();
        assert_eq!(edition(), "2021");
        fs::remove_file(root.join("Cargo.toml")).unwrap();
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
        assert_eq!(edition(), "2024");
    }

    /// rustfmt есть везде, где собирают редактор.
    #[test]
    fn rustfmt_formats_and_names_the_broken_line() {
        let root = TempDir::new("format-rustfmt");
        let home = crate::platform::home().unwrap_or_default();
        let source = program("rustfmt");
        let formatted = format(&job(&root, "a.rs", "fn  a( ){}\n", source.clone()), &home);
        assert_eq!(formatted, Ok("fn a() {}\n".into()));
        let error = format(&job(&root, "a.rs", "fn a() {\n    (1;\n}\n", source), &home);
        assert_eq!(error.unwrap_err().line, Some(1));
    }
}
