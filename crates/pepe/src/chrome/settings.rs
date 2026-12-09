//! Файл настроек `~/.config/pepe/settings.conf`: путь, значения по умолчанию и разбор.

use std::{fs, io, path::PathBuf};

use crate::{lang::syntax::Language, paint::FONT_SIZE, theme::Theme};

pub const FONT_SIZES: std::ops::RangeInclusive<f32> = 8.0..=40.0;
const CLAUDE: &str = "claude --permission-mode acceptEdits";

/// Файл настроек, который редактор создаёт при первом открытии настроек.
pub const TEMPLATE: &str = "\
# Настройки PepeCode. Строка - `ключ = значение`, решётка начинает комментарий.
# Настройки применяются при сохранении этого файла.

# Тема: dark, light, midnight, sand, forest.
theme = dark

# Стиль подсветки синтаксиса поверх темы: theme (как в теме), idea (Darcula из IDEA), темы
# Helix darcula, onedark, monokai, dracula, nord, solarized_dark, gruvbox, catppuccin_mocha,
# tokyonight, github_dark, github_light.
syntax = theme

# Размер шрифта в пикселях, от 8 до 40. Вместе с ним масштабируется весь интерфейс.
font_size = 13

# Размер шрифта кода в редакторе, от 8 до 40; без него - как font_size. Его меняют Ctrl+колесо
# и щипок над текстом, Ctrl+0 возвращает font_size; интерфейс при этом не меняется.
# code_size = 13

# Отдельный цвет поверх темы, в виде #rrggbb:
# background, chrome, inset, raised, text, muted, dim, disabled, hair, strong, control,
# hover, active, shown, current, cursor, accent, selection, picked, primary, primary_hover,
# on_primary, thumb, thumb_hover, found, found_current, changed, changed_word, removed,
# removed_word, error, error_tint, warning, warning_tint, success, info, info_tint, added,
# modified, deleted, untracked, conflict, foreign, blame_new, blame_old,
# значки типов файлов - file.php, file.script, file.json, file.markdown, file.style,
# file.markup, file.rust, file.config, file.sql, file.image, file.archive, file.shell,
# а для подсветки синтаксиса - вид: keyword, string, comment, function, type, constant,
# property, tag, namespace, punctuation, operator, variable.parameter...
# color.cursor = #fcaccb

# Модули языков: подсветка синтаксиса. Выключенный язык не разбирается вовсе.
language.php = on
language.javascript = on
language.typescript = on
language.rust = on
language.html = on
language.json = on
language.css = on
language.sql = on

# Включённый язык - это подсветка и языковой сервер (переход к определению Ctrl+B, реализации
# Ctrl+Alt+B, использования Alt+F7). Сервер редактор находит или ставит сам и запускает, когда
# открыт первый файл языка. Своя команда сервера вместо встроенной:
# server.php = программа аргументы

# Узел GitLab для отчёта о подключениях (Ctrl+Shift+запятая). Токен из переменной
# окружения GITLAB_TOKEN отправляется только на этот узел.
# gitlab = git.example.ru

# Свои проверки кода (раздел Проверки на экране настроек): команда получает пути файлов
# и печатает замечания строками файл:строка: сообщение; {files} - место путей в команде.
# Область: changed - изменённые в git файлы и только изменённые строки, project - весь проект.
# checks.scope = changed
# check.my-rule = php ~/.config/pepe/checks/my-rule.php {files}
# check.my-rule.files = php

# Чаты Claude Code: команда запуска (в редакторе чаты пока спрятаны).
# Режим разрешений и модель задаются её аргументами.
# claude = claude --permission-mode acceptEdits
";

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub theme: Theme,
    /// Имя встроенной темы, поверх которой лежат отдельные цвета.
    pub theme_name: String,
    /// Имя стиля подсветки синтаксиса из `theme::STYLES`.
    pub syntax_name: String,
    /// Во сколько раз интерфейс крупнее исходного: размер шрифта, делённый на 14.
    pub zoom: f32,
    /// Размер шрифта кода в пикселях; `None` - как у интерфейса.
    pub code_size: Option<f32>,
    /// Включённые модули языков, по номерам из `Language::MODULES`.
    pub languages: [bool; Language::MODULES.len()],
    /// Свои команды запуска языковых серверов по тем же номерам; пустая - встроенная.
    pub servers: [String; Language::MODULES.len()],
    /// Узел GitLab: только ему отчёт о подключениях показывает токен `GITLAB_TOKEN`.
    /// Пустая строка - узел не задан.
    pub gitlab: String,
    /// Команда запуска Claude Code для чатов.
    pub claude: String,
    /// Свои проверки кода и что они проверяют: только изменённые файлы или весь проект.
    pub checks: Vec<Check>,
    pub whole_project: bool,
}

/// Своя проверка кода: команда, которая получает файлы и выводит замечания строками
/// `файл:строка: сообщение` (или `файл:строка:столбец: сообщение`).
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub name: String,
    /// Команда; `{files}` заменяется путями файлов, без него пути дописываются в конец.
    pub command: String,
    /// Расширения проверяемых файлов без точки; пусто - любые.
    pub extensions: Vec<String>,
    pub enabled: bool,
}

impl Settings {
    /// Размер шрифта кода в пикселях.
    pub fn code_size(&self) -> f32 {
        self.code_size.unwrap_or((self.zoom * FONT_SIZE).round())
    }

    /// Размер кода к размеру шрифта интерфейса.
    pub fn code_zoom(&self) -> f32 {
        self.code_size() / (self.zoom * FONT_SIZE)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::DARK,
            theme_name: "dark".into(),
            syntax_name: "theme".into(),
            zoom: 1.0,
            code_size: None,
            languages: [true; Language::MODULES.len()],
            servers: Default::default(),
            gitlab: String::new(),
            claude: CLAUDE.to_owned(),
            checks: Vec::new(),
            whole_project: false,
        }
    }
}

pub fn path() -> Option<PathBuf> {
    Some(crate::platform::config()?.join("settings.conf"))
}

/// Читает файл настроек. Файла нет - настройки исходные; файл не читается или он не в UTF-8 -
/// исходные и строка о причине во втором элементе ответа.
pub fn load() -> (Settings, Vec<String>) {
    let read = match path().map(fs::read).unwrap_or(Ok(Vec::new())) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        read => (read.map_err(|error| error.to_string()))
            .and_then(|bytes| String::from_utf8(bytes).map_err(|error| error.to_string())),
    };
    match read {
        Ok(text) => parse(&text),
        Err(error) => (Settings::default(), vec![format!("настройки: {error}")]),
    }
}

/// Разбирает текст файла настроек. Строка, которую не удалось понять, пропускается и попадает
/// во второй элемент ответа с номером и причиной.
pub fn parse(text: &str) -> (Settings, Vec<String>) {
    let mut settings = Settings::default();
    let mut colors = Vec::new();
    let mut problems = Vec::new();
    // Метка порядка байтов в начале файла - не часть первого ключа.
    for (number, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            problems.push((number, "нет знака равенства".into()));
            continue;
        };
        let (key, value) = (key.trim(), uncommented(value.trim()));
        let set = match key.split_once('.') {
            Some(("check", rest)) => check(&mut settings, rest, value),
            Some(("server" | "language", name)) => language(&mut settings, key, name, value),
            Some(("color", name)) => {
                colors.push((number, name, value));
                Ok(())
            }
            _ => plain(&mut settings, key, value),
        };
        let problem = set.err();
        problems.extend(problem.map(|problem| (number, problem)));
    }
    // Стиль подсветки и отдельные цвета ложатся поверх темы, где бы в файле она ни была выбрана.
    let style = crate::theme::STYLES
        .iter()
        .find(|(name, _)| *name == settings.syntax_name);
    if let Some((_, style)) = style {
        settings.theme = settings.theme.styled(style);
    }
    for (number, name, value) in colors {
        let color = value.strip_prefix('#');
        // Знак перед числом разбор шестнадцатеричного числа принял бы за его часть.
        let color =
            color.filter(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()));
        let color = color.and_then(|hex| u32::from_str_radix(hex, 16).ok());
        match (settings.theme.color(name), color) {
            (Some(place), Some(color)) => *place = color,
            (None, _) => problems.push((number, format!("нет цвета \"{name}\""))),
            (_, None) => problems.push((number, format!("цвет \"{value}\" не в виде #rrggbb"))),
        }
    }
    // Проверка без команды ничего не проверит.
    settings.checks.retain(|check| !check.command.is_empty());
    problems.sort();
    let problems = problems.into_iter();

    (
        settings,
        problems
            .map(|(number, problem)| format!("настройки, строка {}: {problem}", number + 1))
            .collect(),
    )
}

/// Ключ без группы: тема, стиль, область проверок, шрифт, Claude, GitLab.
fn plain(settings: &mut Settings, key: &str, value: &str) -> Result<(), String> {
    match key {
        "theme" => {
            settings.theme = Theme::named(value).ok_or(format!("нет темы \"{value}\""))?;
            settings.theme_name = value.to_owned();
        }
        "syntax" => match crate::theme::STYLES
            .iter()
            .any(|(known, _)| *known == value)
        {
            true => settings.syntax_name = value.to_owned(),
            false => return Err(format!("нет стиля подсветки \"{value}\"")),
        },
        "checks.scope" => match value {
            "changed" | "project" => settings.whole_project = value == "project",
            other => {
                return Err(format!(
                    "область проверок - changed или project, а не \"{other}\""
                ));
            }
        },
        "font_size" => match value.parse::<f32>() {
            Ok(size) if FONT_SIZES.contains(&size) => settings.zoom = size / FONT_SIZE,
            _ => return Err(format!("размер шрифта \"{value}\" не число от 8 до 40")),
        },
        "code_size" => match value.parse::<f32>() {
            Ok(size) if FONT_SIZES.contains(&size) => settings.code_size = Some(size),
            _ => {
                return Err(format!(
                    "размер шрифта кода \"{value}\" не число от 8 до 40"
                ));
            }
        },
        "claude" => settings.claude = value.to_owned(),
        "gitlab" => {
            let named = value
                .chars()
                .all(|sign| sign.is_alphanumeric() || ".-:".contains(sign));
            if !named || value.starts_with('-') {
                return Err(format!("узел GitLab \"{value}\" - не имя узла"));
            }
            settings.gitlab = value.to_owned();
        }
        // Колонка авторов строк включается на ходу: ключ принимается, но не действует.
        "blame" => {}
        _ => return Err(format!("нет настройки \"{key}\"")),
    }

    Ok(())
}

/// Ключ проверки `check.<имя>[.<часть>]`: `rest` - всё после `check.`.
fn check(settings: &mut Settings, rest: &str, value: &str) -> Result<(), String> {
    let (name, part) = rest.split_once('.').unwrap_or((rest, ""));
    let at = match settings.checks.iter().position(|check| check.name == name) {
        Some(at) => at,
        None => {
            settings.checks.push(Check {
                name: name.to_owned(),
                command: String::new(),
                extensions: Vec::new(),
                enabled: true,
            });
            settings.checks.len() - 1
        }
    };
    let check = &mut settings.checks[at];
    match part {
        "" => check.command = value.to_owned(),
        "files" => {
            let list = value
                .split([',', ' '])
                .map(|part| part.trim_start_matches("*.").trim());
            check.extensions = list
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect();
        }
        "enabled" => check.enabled = switch("проверка", value)?,
        other => return Err(format!("у проверки нет настройки \"{other}\"")),
    }

    Ok(())
}

/// Ключ модуля языка: `server.<модуль>` - команда сервера, `language.<модуль>` - on или off.
fn language(settings: &mut Settings, key: &str, name: &str, value: &str) -> Result<(), String> {
    let module = (Language::MODULES.iter())
        .position(|&module| module == name)
        .ok_or(format!("нет модуля языка \"{name}\""))?;
    match key.starts_with("server.") {
        true => settings.servers[module] = value.to_owned(),
        false => settings.languages[module] = switch("модуль языка", value)?,
    }

    Ok(())
}

/// Переключатель `what`: `on` или `off`, иначе ошибка.
fn switch(what: &str, value: &str) -> Result<bool, String> {
    match value {
        "on" => Ok(true),
        "off" => Ok(false),
        other => Err(format!(
            "{what} включается словом on или off, а не \"{other}\""
        )),
    }
}

/// Текст файла настроек, в котором ключу `key` задано значение `value`: меняется первая строка
/// с этим ключом, а без неё строка дописывается в конец. Остальные строки и комментарии, BOM
/// и переводы строк файла остаются.
pub fn set(text: &str, key: &str, value: &str) -> String {
    let named = |line: &str| {
        line.split_once('=')
            .is_some_and(|(name, _)| name.trim() == key)
    };
    let (mut out, body) = match text.strip_prefix('\u{feff}') {
        Some(body) => (String::from('\u{feff}'), body),
        None => (String::new(), text),
    };
    let newline = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let line = format!("{key} = {value}");
    let mut found = false;
    for piece in body.split_inclusive('\n') {
        let content = piece.trim_end_matches(['\n', '\r']);
        if !found && named(content) {
            found = true;
            out += &line;
            out += &piece[content.len()..];
        } else {
            out += piece;
        }
    }
    if !found {
        if !body.is_empty() && !body.ends_with('\n') {
            out += newline;
        }
        out += &line;
        out += newline;
    }

    out
}

/// Значение без комментария: комментарий начинается с решётки после пробела или таба;
/// решётка в начале значения - запись цвета.
fn uncommented(value: &str) -> &str {
    let comment = value
        .match_indices('#')
        .find(|&(at, _)| value[..at].ends_with([' ', '\t']));

    comment.map_or(value, |(at, _)| value[..at].trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comment_starts_only_after_a_space() {
        assert_eq!(uncommented("grep -c '#x' # счёт"), "grep -c '#x'");
        assert_eq!(uncommented("a#b"), "a#b");
        assert_eq!(uncommented("value\t# заметка"), "value");
    }

    #[test]
    fn template_is_the_default_settings() {
        assert_eq!(parse(TEMPLATE), (Settings::default(), Vec::new()));
        assert_eq!(parse(""), (Settings::default(), Vec::new()));
    }

    #[test]
    fn theme_font_size_and_single_colors_are_read() {
        let (settings, problems) =
            parse("color.cursor = #ff0000  # красный\ntheme=light\n  font_size = 19.5 # крупнее\n");

        assert_eq!(problems, Vec::<String>::new());
        assert_eq!((settings.zoom, settings.code_size), (1.5, None));
        let code = parse("font_size = 16\ncode_size = 20\n").0;
        assert_eq!(code.code_size, Some(20.0));
        assert_eq!(code.code_zoom(), 20.0 / 16.0);
        assert!(!parse("code_size = 99\n").1.is_empty());
        assert_eq!(settings.theme.cursor, 0xff0000);
        assert_eq!(
            settings.theme.background,
            Theme::named("light").unwrap().background
        );
    }

    #[test]
    fn language_modules_are_switched_by_name() {
        let (settings, problems) = parse(
            "language.php = off\nlanguage.rust = on # да\nlanguage.cobol = on\nlanguage.html = maybe\n",
        );

        assert!(!settings.languages[0]);
        assert!(settings.languages[1..].iter().all(|&on| on));
        assert_eq!(
            problems,
            [
                "настройки, строка 3: нет модуля языка \"cobol\"",
                "настройки, строка 4: модуль языка включается словом on или off, а не \"maybe\"",
            ]
        );
    }

    #[test]
    fn checks_are_switched_only_by_on_or_off() {
        let (settings, problems) =
            parse("check.x = a\ncheck.x.enabled = of\ncheck.y = b\ncheck.y.enabled = off\n");

        assert!(settings.checks[0].enabled && !settings.checks[1].enabled);
        assert_eq!(
            problems,
            ["настройки, строка 2: проверка включается словом on или off, а не \"of\""]
        );
    }

    #[test]
    fn server_commands_are_set_by_language_name() {
        let text = "server.php = node /x/i.js --stdio # свой\nserver.rust =\nserver.cobol = c\n";
        let (settings, problems) = parse(text);

        assert_eq!(settings.servers[0], "node /x/i.js --stdio");
        assert_eq!(settings.servers[3], "");
        assert_eq!(settings.servers[1], "");
        assert_eq!(
            problems,
            ["настройки, строка 3: нет модуля языка \"cobol\""]
        );
    }

    #[test]
    fn set_replaces_the_line_of_the_key_or_adds_one() {
        let text = "# тема\ntheme = dark # так\n# font_size = 9\n";

        assert_eq!(
            set(text, "theme", "sand"),
            "# тема\ntheme = sand\n# font_size = 9\n"
        );
        assert_eq!(
            set(text, "font_size", "16"),
            format!("{text}font_size = 16\n")
        );
        assert_eq!(
            set("\u{feff}theme = dark\r\nfont_size = 9\r\n", "theme", "sand"),
            "\u{feff}theme = sand\r\nfont_size = 9\r\n"
        );
        assert_eq!(
            set("theme = dark\r\n# x", "font_size", "16"),
            "theme = dark\r\n# x\r\nfont_size = 16\r\n"
        );
        assert_eq!(set("", "theme", "sand"), "theme = sand\n");
        assert!(!parse(&set(TEMPLATE, "language.php", "off")).0.languages[0]);
        assert_eq!(
            parse(&set(TEMPLATE, "theme", "forest")).0.theme_name,
            "forest"
        );
    }

    #[test]
    fn lines_that_make_no_sense_are_reported_and_skipped() {
        let (settings, problems) = parse(
            "theme = neon\nfont_size = 99\nwat = 1\nпросто слова\ncolor.nose = #000000\ncolor.text = red\nfont_size = 16\ncolor.dim = #+12345\n",
        );

        assert_eq!(settings.theme, Theme::DARK);
        assert_eq!(settings.zoom, 16.0 / FONT_SIZE);
        assert_eq!(
            problems,
            [
                "настройки, строка 1: нет темы \"neon\"",
                "настройки, строка 2: размер шрифта \"99\" не число от 8 до 40",
                "настройки, строка 3: нет настройки \"wat\"",
                "настройки, строка 4: нет знака равенства",
                "настройки, строка 5: нет цвета \"nose\"",
                "настройки, строка 6: цвет \"red\" не в виде #rrggbb",
                "настройки, строка 8: цвет \"#+12345\" не в виде #rrggbb",
            ]
        );
    }
}
