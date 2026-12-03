//! Файл настроек `~/.config/pepe/settings.conf`: путь, значения по умолчанию и разбор.

use std::{env, fs, io, path::PathBuf};

use crate::{paint::FONT_SIZE, syntax::Language, theme::Theme};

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
font_size = 14

# Отдельный цвет поверх темы, в виде #rrggbb:
# background, chrome, text, dim, cursor, selection, shown, thumb, found, changed,
# а для подсветки синтаксиса: keyword, string, comment, function, type, constant, property, tag.
# color.cursor = #ffb454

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

# Чаты Claude Code (Ctrl+L - сообщение, Ctrl+Shift+L - сохранённые чаты): команда запуска.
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

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::DARK,
            theme_name: "dark".into(),
            syntax_name: "theme".into(),
            zoom: 1.0,
            languages: [true; Language::MODULES.len()],
            servers: Default::default(),
            gitlab: String::new(),
            claude: CLAUDE.to_owned(),
            checks: Vec::new(),
            whole_project: false,
        }
    }
}

/// `~/` в начале слов команды `command` - домашний каталог `home`.
pub fn expand_home(command: &str, home: &str) -> String {
    let mut expanded = String::with_capacity(command.len());
    let mut start = true;
    let mut rest = command;
    while let Some(sign) = rest.chars().next() {
        if start && rest.starts_with("~/") {
            expanded.push_str(home);
            rest = &rest[1..];
            start = false;
            continue;
        }
        expanded.push(sign);
        start = sign.is_whitespace();
        rest = &rest[sign.len_utf8()..];
    }

    expanded
}

/// Путь `path` с домашним каталогом `home` в начале, записанным как `~`.
pub fn shorten_home(path: &std::path::Path, home: &str) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if !home.is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

/// Файл настроек: `$XDG_CONFIG_HOME/pepe/settings.conf`, по умолчанию в `~/.config`.
pub fn path() -> Option<PathBuf> {
    let config = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let config = config.or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".config")))?;

    Some(config.join("pepe/settings.conf"))
}

/// Читает файл настроек. Файла нет - настройки исходные; файл не читается или он не в UTF-8 -
/// исходные и строка о причине во втором элементе ответа.
pub fn load() -> (Settings, Vec<String>) {
    let read = path().map(fs::read).unwrap_or(Ok(Vec::new()));
    match read.map(String::from_utf8) {
        Ok(Ok(text)) => parse(&text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => parse(""),
        Ok(Err(error)) => (Settings::default(), vec![format!("настройки: {error}")]),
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
        let problem = match line
            .split_once('=')
            .map(|(key, value)| (key.trim(), value.trim()))
        {
            Some(("theme", name)) => match Theme::named(uncommented(name)) {
                Some(theme) => {
                    settings.theme = theme;
                    settings.theme_name = uncommented(name).to_owned();
                    None
                }
                None => Some(format!("нет темы \"{}\"", uncommented(name))),
            },
            Some(("syntax", name)) => {
                let name = uncommented(name);
                match crate::theme::STYLES.iter().any(|(known, _)| *known == name) {
                    true => {
                        settings.syntax_name = name.to_owned();
                        None
                    }
                    false => Some(format!("нет стиля подсветки \"{name}\"")),
                }
            }
            Some(("checks.scope", scope)) => match uncommented(scope) {
                "changed" | "project" => {
                    settings.whole_project = uncommented(scope) == "project";
                    None
                }
                other => Some(format!(
                    "область проверок - changed или project, а не \"{other}\""
                )),
            },
            Some((key, value)) if key.starts_with("check.") => {
                let rest = &key["check.".len()..];
                let (name, part) = rest.split_once('.').unwrap_or((rest, ""));
                let value = uncommented(value);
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
                    "" => {
                        check.command = value.to_owned();
                        None
                    }
                    "files" => {
                        let list = value
                            .split([',', ' '])
                            .map(|part| part.trim_start_matches("*.").trim());
                        check.extensions = list
                            .filter(|part| !part.is_empty())
                            .map(str::to_owned)
                            .collect();
                        None
                    }
                    "enabled" => {
                        check.enabled = value != "off";
                        None
                    }
                    other => Some(format!("у проверки нет настройки \"{other}\"")),
                }
            }
            Some(("font_size", size)) => match uncommented(size).parse::<f32>() {
                Ok(size) if FONT_SIZES.contains(&size) => {
                    settings.zoom = size / FONT_SIZE;
                    None
                }
                _ => Some(format!(
                    "размер шрифта \"{}\" не число от 8 до 40",
                    uncommented(size)
                )),
            },
            Some(("claude", command)) => {
                settings.claude = uncommented(command).to_owned();
                None
            }
            Some(("gitlab", host)) => {
                let host = uncommented(host);
                let named = host
                    .chars()
                    .all(|sign| sign.is_alphanumeric() || ".-:".contains(sign));
                if named && !host.starts_with('-') {
                    settings.gitlab = host.to_owned();
                    None
                } else {
                    Some(format!("узел GitLab \"{host}\" - не имя узла"))
                }
            }
            // Колонка авторов строк включается на ходу: ключ принимается, но не действует.
            Some(("blame", _)) => None,
            Some((key, command)) if key.starts_with("server.") => {
                let name = &key["server.".len()..];
                match Language::MODULES.iter().position(|&module| module == name) {
                    Some(module) => {
                        settings.servers[module] = uncommented(command).to_owned();
                        None
                    }
                    None => Some(format!("нет модуля языка \"{name}\"")),
                }
            }
            Some((key, switch)) if key.starts_with("language.") => {
                let name = &key["language.".len()..];
                let module = Language::MODULES.iter().position(|&module| module == name);
                match (module, uncommented(switch)) {
                    (Some(module), switch @ ("on" | "off")) => {
                        settings.languages[module] = switch == "on";
                        None
                    }
                    (None, _) => Some(format!("нет модуля языка \"{name}\"")),
                    (_, switch) => Some(format!(
                        "модуль языка включается словом on или off, а не \"{switch}\""
                    )),
                }
            }
            Some((key, value)) if key.starts_with("color.") => {
                colors.push((number, &key["color.".len()..], uncommented(value)));
                None
            }
            Some((key, _)) => Some(format!("нет настройки \"{key}\"")),
            None => Some("нет знака равенства".into()),
        };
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

/// Текст файла настроек, в котором ключу `key` задано значение `value`: меняется первая строка
/// с этим ключом, а без неё строка дописывается в конец. Остальные строки и комментарии остаются.
pub fn set(text: &str, key: &str, value: &str) -> String {
    let named = |line: &str| {
        line.split_once('=')
            .is_some_and(|(name, _)| name.trim() == key)
    };
    let line = format!("{key} = {value}");
    let mut lines: Vec<&str> = text.lines().collect();
    match lines.iter().position(|line| named(line)) {
        Some(at) => lines[at] = &line,
        None => lines.push(&line),
    }

    lines.join("\n") + "\n"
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
    fn home_is_expanded_only_at_word_starts_and_shortened_back() {
        let command = "sh ~/a/x~/b.sh '~/c' ~/d";
        assert_eq!(expand_home(command, "/h"), "sh /h/a/x~/b.sh '~/c' /h/d");
        let path = std::path::Path::new("/h/.config/pepe/checks/a.sh");
        assert_eq!(shorten_home(path, "/h"), "~/.config/pepe/checks/a.sh");
        assert_eq!(shorten_home(path, "/other"), "/h/.config/pepe/checks/a.sh");
    }

    #[test]
    fn template_is_the_default_settings() {
        assert_eq!(parse(TEMPLATE), (Settings::default(), Vec::new()));
        assert_eq!(parse(""), (Settings::default(), Vec::new()));
    }

    #[test]
    fn theme_font_size_and_single_colors_are_read() {
        let (settings, problems) =
            parse("color.cursor = #ff0000  # красный\ntheme=light\n  font_size = 21 # крупнее\n");

        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(settings.zoom, 1.5);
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
        assert_eq!(settings.zoom, 16.0 / 14.0);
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
