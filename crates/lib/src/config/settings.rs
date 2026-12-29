//! Файл настроек `settings.conf`: где он лежит, значения по умолчанию, разбор и
//! изменение строк.

use std::{
    io,
    path::{Path, PathBuf},
};

use pepe_core::{INDENT_SIZES, IndentStyle, IndentationLayer};
use pepe_ui::draw::{BUILT_IN_CODE_FONT, FONT_SIZE};

use crate::format::{FormatSetting, FormatSource};
use crate::keymap;
use crate::lsp::registry::{Install, ServerOverride};
use crate::text::{self, LanguageChoice, Phrase, UiLanguage, UiText, t};
use crate::{lang::syntax::Language, lsp::registry::interned, platform, theme::Theme};

/// Пределы размера шрифта интерфейса и кода. Действуют в файле, на экране настроек и при
/// Ctrl+колесе.
pub const FONT_SIZES: std::ops::RangeInclusive<f32> = 8.0..=40.0;

/// Файл настроек, который редактор создаёт при первом открытии настроек.
pub fn template() -> &'static str {
    template_in(text::language())
}

/// Образец файла настроек на языке `language`: на месте `{config}` и `{data}` - каталоги этой
/// системы.
pub fn template_in(language: UiLanguage) -> &'static str {
    let template = text::text_in(language, UiText::SettingsTemplate);
    let template = template.replace("{config}", platform::SHOWN_CONFIG);

    interned(&template.replace("{data}", platform::SHOWN_DATA))
}

/// То же для файла, который создаёт запись значений `values`: если среди них язык интерфейса,
/// образец уже на нём.
pub fn new_file_template(values: &[(String, Option<String>)]) -> &'static str {
    let choice = (values.iter())
        .find(|(key, _)| key == "ui_language")
        .and_then(|(_, value)| LanguageChoice::from_id(value.as_deref()?));
    let language = match choice {
        Some(LanguageChoice::Fixed(language)) => language,
        Some(LanguageChoice::System) | None => text::language(),
    };

    template_in(language)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub theme: Theme,
    /// Имя встроенной темы, поверх которой лежат отдельные цвета.
    pub theme_name: String,
    /// Имя стиля подсветки синтаксиса из `theme::STYLES`.
    pub syntax_name: String,
    pub ui_language: LanguageChoice,
    /// Во сколько раз интерфейс крупнее исходного: размер шрифта, делённый на 14.
    pub zoom: f32,
    /// Размер шрифта кода в пикселях; `None` - как у интерфейса.
    pub code_size: Option<f32>,
    /// Семейство шрифта кода. Если такого шрифта в системе нет, действует встроенный, а имя
    /// остаётся.
    pub code_font: String,
    /// Сливать знаки вроде `=>` в один, если шрифт это умеет.
    pub ligatures: bool,
    /// Включённые модули языков, по номерам из `Language::MODULES`.
    pub languages: [bool; Language::MODULES.len()],
    /// Записи языковых серверов из настроек по тем же номерам; вместо пустой действует встроенная.
    pub servers: [ServerOverride; Language::MODULES.len()],
    /// Узел GitLab. Токен из `GITLAB_TOKEN` отправляется только ему. Пустая
    /// строка - узел не задан.
    pub gitlab: String,
    /// Путь программы `git-lfs`; пустой - она ищется в `PATH`.
    pub git_lfs: String,
    /// Свои проверки кода и что они проверяют: только изменённые файлы или весь проект.
    pub checks: Vec<Check>,
    pub whole_project: bool,
    /// Строки вкладок переносятся по ширине панели, пока у вкладки перенос не переключили.
    pub wrap: bool,
    /// Отступ файлов всех языков и поверх него - модулей языков, по номерам из `Language::MODULES`.
    pub indentation: IndentationLayer,
    pub language_indentation: [LanguageIndentation; Language::MODULES.len()],
    /// Форматирование модулей языков, по тем же номерам.
    pub formats: [FormatSetting; Language::MODULES.len()],
    /// Показывать в коде подсказки языкового сервера: имена параметров у аргументов.
    pub inlays: bool,
    /// Отмечать в тексте невидимые символы: места нулевой ширины и управляющие направлением.
    pub invisibles: bool,
    /// Директории, внутри которых есть изменённые, добавленные или не отслеживаемые файлы, показываются
    /// цветом изменённого файла.
    pub changed_folders: bool,
    /// Раскладка, в которой учтены переопределения `key.*`.
    pub keymap: keymap::Bindings,
    /// Редактор сам проверяет, не вышла ли новая версия.
    pub check_updates: bool,
    /// Ошибки в строках `key.*`: действие и текст ошибки с номером строки.
    pub key_problems: Vec<(pepe_ui::keys::KeyAction, String)>,
    /// Строки с незнакомыми ключами, текстом для журнала: их пишет другая версия редактора.
    pub unknown_keys: Vec<String>,
}

/// Почему строка файла настроек не действует.
enum LineError {
    /// Такого ключа у этой версии нет.
    UnknownKey(String),
    /// У знакомого ключа неверное значение, или строка не разобрана.
    Invalid(String),
}

impl From<String> for LineError {
    fn from(error: String) -> Self {
        LineError::Invalid(error)
    }
}

/// Своя проверка кода: команда, которая получает файлы и выводит замечания строками
/// `файл:строка: сообщение` (или `файл:строка:столбец: сообщение`).
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub name: String,
    /// Команда. Вместо `{files}` подставляются пути файлов, а если его нет, они дописываются в
    /// конец.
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

    /// Во сколько раз шрифт кода крупнее шрифта интерфейса.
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
            ui_language: LanguageChoice::default(),
            zoom: 1.0,
            code_size: None,
            code_font: BUILT_IN_CODE_FONT.to_owned(),
            ligatures: false,
            languages: [true; Language::MODULES.len()],
            servers: std::array::from_fn(|_| ServerOverride::default()),
            gitlab: String::new(),
            git_lfs: String::new(),
            checks: Vec::new(),
            whole_project: false,
            wrap: false,
            indentation: IndentationLayer::default(),
            language_indentation: [LanguageIndentation::default(); Language::MODULES.len()],
            formats: std::array::from_fn(|_| FormatSetting::default()),
            inlays: true,
            invisibles: true,
            changed_folders: true,
            keymap: keymap::Bindings::default(),
            check_updates: true,
            key_problems: Vec::new(),
            unknown_keys: Vec::new(),
        }
    }
}

/// Размер шрифта кода `size` после шага `step`: целое число в пределах `FONT_SIZES`.
pub fn code_size(size: f32, step: i32) -> f32 {
    (size.round() + step as f32).clamp(*FONT_SIZES.start(), *FONT_SIZES.end())
}

pub fn path() -> Option<PathBuf> {
    Some(crate::platform::config()?.join("settings.conf"))
}

/// Читает файл настроек `path`. Если файла нет, возвращает настройки по умолчанию. Если файл не
/// читается или он не в UTF-8, возвращает их же и строку с причиной.
pub fn load(path: Option<&Path>) -> (Settings, Vec<String>) {
    let file_bytes = path.map(|path| {
        crate::infra::util::read_regular(path, crate::infra::util::MAX_STATE_FILE_SIZE)
    });
    let file_text = match file_bytes.unwrap_or(Ok(Vec::new())) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        file_bytes => (file_bytes.map_err(|error| error.to_string()))
            .and_then(|bytes| String::from_utf8(bytes).map_err(|error| error.to_string())),
    };
    match file_text {
        Ok(text) => parse(&text),
        Err(error) => (
            Settings::default(),
            vec![Phrase::SettingsUnreadable(&error).to_string()],
        ),
    }
}

/// Разбирает текст файла настроек. Строка, которую не удалось понять, пропускается и попадает
/// во второй элемент ответа с номером и причиной, а строка с незнакомым ключом - в
/// `Settings::unknown_keys`.
pub fn parse(text: &str) -> (Settings, Vec<String>) {
    let mut settings = Settings::default();
    let mut colors = Vec::new();
    let (mut problems, mut unknown_keys) = (Vec::new(), Vec::new());
    // Метка порядка байтов в начале файла не должна попасть в первый ключ.
    for (number, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            problems.push((number, t(UiText::NoEquals).into()));
            continue;
        };
        let (key, value) = (key.trim(), strip_comment(value.trim()));
        let result = match key.split_once('.') {
            Some(("check", rest)) => check(&mut settings, rest, value),
            Some(("server" | "language", name)) => language(&mut settings, key, name, value),
            Some((key @ ("indent" | "tab_width"), name)) => {
                language_module(name).and_then(|module| {
                    let layer = &mut settings.language_indentation[module];

                    indent(&mut layer.layer, key, value)?;
                    if key == "indent" {
                        layer.is_auto = value == "auto";
                    }

                    Ok(())
                })
            }
            Some(("format", name)) => language_module(name).map(|module| {
                let source = (!value.is_empty()).then(|| FormatSource::parse(value));
                settings.formats[module].source = source;
            }),
            Some(("format_on_save", name)) => language_module(name).and_then(|module| {
                settings.formats[module].on_save = switch(t(UiText::FormatOnSave), value)?;

                Ok(())
            }),
            Some(("key", id)) => keys(&mut settings, id, value),
            Some(("color", name)) => {
                colors.push((number, name, value));
                Ok(())
            }
            _ => plain(&mut settings, key, value),
        };
        let problem = match result {
            Ok(()) => None,
            Err(LineError::Invalid(problem)) => Some(problem),
            Err(LineError::UnknownKey(problem)) => {
                unknown_keys.push((number, problem));
                None
            }
        };
        let action = key.strip_prefix("key.").and_then(keymap::act);
        if let (Some(action), Some(problem)) = (action, &problem) {
            let line = Phrase::SettingsLine {
                line: number + 1,
                problem,
            };
            settings.key_problems.push((action, line.to_string()));
        }
        problems.extend(problem.map(|problem| (number, problem)));
    }
    // Стиль подсветки и отдельные цвета ложатся поверх темы, где бы в файле она ни была выбрана.
    let style = crate::theme::STYLES
        .iter()
        .find(|(name, _)| *name == settings.syntax_name);
    if let Some((_, style)) = style {
        settings.theme = settings.theme.styled(style);
    }
    // Свой цвет вида подсветки важнее цвета вида, в который он вложен, где бы ни стояла строка.
    colors.sort_by_key(|(_, name, _)| Theme::full_color_name(name).len());
    for (number, name, value) in colors {
        let hex = value.strip_prefix('#');
        // `from_str_radix` принял бы и число со знаком, поэтому проверяются все символы.
        let hex =
            hex.filter(|hex| hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()));
        let color = hex.and_then(|hex| u32::from_str_radix(hex, 16).ok());
        let is_known = match color {
            Some(color) => settings.theme.set_color(name, color),
            None => settings.theme.color(name).is_some(),
        };
        match color {
            _ if !is_known => unknown_keys.push((number, Phrase::NoColor(&name).to_string())),
            Some(_) => {}
            None => problems.push((number, Phrase::BadColor(&value).to_string())),
        }
    }
    // Проверку без команды запустить нельзя.
    settings.checks.retain(|check| !check.command.is_empty());
    let in_order = |mut problems: Vec<(usize, String)>| -> Vec<String> {
        problems.sort();
        let text = |(number, problem): (usize, String)| {
            let problem = &problem;

            Phrase::SettingsLine {
                line: number + 1,
                problem,
            }
            .to_string()
        };

        problems.into_iter().map(text).collect()
    };
    settings.unknown_keys = in_order(unknown_keys);

    (settings, in_order(problems))
}

/// Применяет ключ без группы: тему, стиль, область проверок, шрифт, перенос строк, путь git-lfs,
/// узел GitLab.
fn plain(settings: &mut Settings, key: &str, value: &str) -> Result<(), LineError> {
    match key {
        "theme" => {
            settings.theme = Theme::named(value).ok_or(Phrase::NoTheme(&value).to_string())?;
            settings.theme_name = value.to_owned();
        }
        "syntax" => match crate::theme::STYLES.iter().any(|(name, _)| *name == value) {
            true => settings.syntax_name = value.to_owned(),
            false => return Err(Phrase::NoStyle(&value).to_string().into()),
        },
        "ui_language" => {
            settings.ui_language =
                LanguageChoice::from_id(value).ok_or(Phrase::NoLanguage(&value).to_string())?;
        }
        "checks.scope" => match value {
            "changed" | "project" => settings.whole_project = value == "project",
            other => return Err(Phrase::BadScope(&other).to_string().into()),
        },
        "font_size" => match value.parse::<f32>() {
            Ok(size) if FONT_SIZES.contains(&size) => settings.zoom = size / FONT_SIZE,
            _ => return Err(Phrase::BadFontSize(&value).to_string().into()),
        },
        "code_size" => match value.parse::<f32>() {
            Ok(size) if FONT_SIZES.contains(&size) => settings.code_size = Some(size),
            _ => return Err(Phrase::BadCodeSize(&value).to_string().into()),
        },
        "code_font" => {
            settings.code_font = match value {
                "" => BUILT_IN_CODE_FONT.to_owned(),
                family => family.to_owned(),
            };
        }
        "ligatures" => settings.ligatures = switch(t(UiText::Ligatures), value)?,
        "git_lfs" => settings.git_lfs = value.to_owned(),
        "wrap" => settings.wrap = switch(t(UiText::WrapSetting), value)?,
        "indent" | "tab_width" => indent(&mut settings.indentation, key, value)?,
        "inlay_hints" => settings.inlays = switch(t(UiText::InlayHints), value)?,
        "invisible_characters" => {
            settings.invisibles = switch(t(UiText::InvisibleCharacters), value)?;
        }
        "changed_folders" => {
            settings.changed_folders = switch(t(UiText::ChangedFolders), value)?;
        }
        "check_updates" => {
            settings.check_updates = switch(t(UiText::CheckUpdates), value)?;
        }
        "gitlab" => {
            if !is_host(value) {
                return Err(Phrase::BadGitlabHost(&value).to_string().into());
            }
            settings.gitlab = value.to_owned();
        }
        // Колонка авторов строк включается на ходу: ключ принимается, но не действует.
        "blame" => {}
        _ => return Err(LineError::UnknownKey(Phrase::NoSetting(&key).to_string())),
    }

    Ok(())
}

/// Отступ одного языка из файла настроек.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LanguageIndentation {
    pub layer: IndentationLayer,
    /// `indent.<язык> = auto`: отступ определяется по файлу, хотя у остальных языков он задан.
    pub is_auto: bool,
}

impl LanguageIndentation {
    /// Отступ языка поверх общего `common`.
    pub fn over(self, common: IndentationLayer) -> IndentationLayer {
        let common = match self.is_auto {
            true => IndentationLayer {
                tab_width: common.tab_width,
                ..IndentationLayer::default()
            },
            false => common,
        };

        self.layer.or(common)
    }
}

/// Применяет ключ отступа: `indent` - `auto`, `tab` или число пробелов, `tab_width` - ширина таба.
fn indent(layer: &mut IndentationLayer, key: &str, value: &str) -> Result<(), String> {
    let size = (value.parse().ok()).filter(|size| INDENT_SIZES.contains(size));
    match (key, value, size) {
        ("tab_width", _, Some(_)) => layer.tab_width = size,
        ("tab_width", ..) => return Err(Phrase::BadTabWidth(&value).to_string()),
        (_, "auto", _) => (layer.style, layer.size) = (None, None),
        (_, "tab", _) => (layer.style, layer.size) = (Some(IndentStyle::Tabs), None),
        (_, _, Some(_)) => (layer.style, layer.size) = (Some(IndentStyle::Spaces), size),
        _ => return Err(Phrase::BadIndent(&value).to_string()),
    }

    Ok(())
}

/// Номер модуля языка с именем `name`.
fn language_module(name: &str) -> Result<usize, LineError> {
    let error = || LineError::UnknownKey(Phrase::UnknownModule(&name).to_string());

    crate::lsp::registry::module(name).ok_or_else(error)
}

/// Применяет ключ проверки `check.<имя>[.<часть>]`; `subkey` - всё, что стоит после `check.`.
fn check(settings: &mut Settings, subkey: &str, value: &str) -> Result<(), LineError> {
    let (name, part) = subkey.split_once('.').unwrap_or((subkey, ""));
    let index = match settings.checks.iter().position(|check| check.name == name) {
        Some(index) => index,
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
    let check = &mut settings.checks[index];
    match part {
        "" => check.command = value.to_owned(),
        "files" => {
            let extensions = value
                .split([',', ' '])
                .map(|extension| extension.trim_start_matches("*.").trim());
            check.extensions = extensions
                .filter(|extension| !extension.is_empty())
                .map(str::to_owned)
                .collect();
        }
        "enabled" => check.enabled = switch(t(UiText::CheckSubject), value)?,
        other => {
            return Err(LineError::UnknownKey(
                Phrase::NoCheckSetting(&other).to_string(),
            ));
        }
    }

    Ok(())
}

/// Применяет ключ модуля языка: `server.<модуль>` задаёт команду сервера,
/// `server.<модуль>.install` - способ его установки, `server.<модуль>.name` - имя,
/// `language.<модуль>` включает или выключает модуль.
fn language(
    settings: &mut Settings,
    key: &str,
    subkey: &str,
    value: &str,
) -> Result<(), LineError> {
    let (name, part) = subkey.split_once('.').unwrap_or((subkey, ""));
    let module = language_module(name)?;
    let server = &mut settings.servers[module];
    match (key.starts_with("server."), part) {
        (true, "") => server.command = value.to_owned(),
        (true, "install") => server.install = Some(Install::parse(value)?),
        (true, "name") => server.name = value.to_owned(),
        (false, "") => settings.languages[module] = switch(t(UiText::ModuleSubject), value)?,
        _ => return Err(LineError::UnknownKey(Phrase::NoSetting(&key).to_string())),
    }

    Ok(())
}

/// Применяет ключ `key.<действие>`: его значение - все сочетания действия. Если пользователь уже
/// отдал сочетание другому действию выше по файлу, строка считается ошибочной и работает первое
/// назначение.
fn keys(settings: &mut Settings, id: &str, value: &str) -> Result<(), LineError> {
    let unknown_action = || LineError::UnknownKey(Phrase::NoAct(&id).to_string());
    let action = keymap::act(id).ok_or_else(unknown_action)?;
    let shortcuts =
        keymap::parse(value).map_err(|piece| Phrase::BadShortcut(&piece).to_string())?;
    let error = match settings.keymap.set(action, shortcuts) {
        Ok(()) => return Ok(()),
        Err(error) => error,
    };
    let problem = match error {
        keymap::BindError::NotChangeable(action) => Phrase::FixedAct(&action.name()).to_string(),
        keymap::BindError::TakenByFixed(shortcut, context) => Phrase::LockedShortcut {
            shortcut: &shortcut,
            context: &context.name(),
        }
        .to_string(),
        keymap::BindError::TypesText(shortcut, context) => Phrase::TypingShortcut {
            shortcut: &shortcut,
            context: &context.name(),
        }
        .to_string(),
        keymap::BindError::Collision {
            shortcut,
            context,
            first,
        } => Phrase::ShortcutCollision {
            shortcut: &shortcut,
            context: &context.name(),
            first: &first.name(),
            second: &action.name(),
        }
        .to_string(),
    };

    Err(problem.into())
}

/// Годится ли `value` именем узла с портом или без; пустое значит, что узла нет.
fn is_host(value: &str) -> bool {
    let is_allowed = |char: char| char.is_alphanumeric() || ".-:".contains(char);

    value.chars().all(is_allowed) && !value.starts_with('-')
}

/// Узел из набранного: годится и адрес из браузера. `None` - узла в нём нет.
pub fn typed_host(typed_text: &str) -> Option<&str> {
    let text = typed_text.trim();
    let address = text.split_once("://").map_or(text, |(_, address)| address);
    let host = address.split('/').next().unwrap_or_default();

    is_host(host).then_some(host)
}

/// Читает значение переключателя `subject`: `on` или `off`, иначе ошибка.
fn switch(subject: &str, value: &str) -> Result<bool, String> {
    match value {
        "on" => Ok(true),
        "off" => Ok(false),
        other => Err(Phrase::OnOff {
            subject: &subject,
            value: &other,
        }
        .to_string()),
    }
}

/// Возвращает текст файла настроек, в котором ключу `key` задано значение `value`. Меняется первая
/// строка с этим ключом, а если её нет, строка дописывается в конец. Повторные строки ключа
/// убираются: при чтении победила бы последняя. Остальные строки, комментарии, в том числе в самой
/// строке ключа, BOM и переводы строк сохраняются.
pub fn set(text: &str, key: &str, value: &str) -> String {
    let is_key_line = |line: &str| {
        line.split_once('=')
            .is_some_and(|(name, _)| name.trim() == key)
    };
    let (mut out, body) = match text.strip_prefix('\u{feff}') {
        Some(body) => (String::from('\u{feff}'), body),
        None => (String::new(), text),
    };
    let newline = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let line = format!("{key} = {value}");
    let mut is_replaced = false;
    for piece in body.split_inclusive('\n') {
        let content = piece.trim_end_matches(['\n', '\r']);
        match (is_key_line(content), is_replaced) {
            (true, false) => {
                is_replaced = true;
                out += &line;
                let comment = comment_tail(content);
                match value.is_empty() && comment.trim_start().starts_with('#') {
                    // Решётка без пробела за ней сама стала бы значением.
                    true => out += &comment.replacen('#', "# ", 1),
                    false => out += comment,
                }
                out += &piece[content.len()..];
            }
            (true, true) => {}
            (false, _) => out += piece,
        }
    }
    if !is_replaced {
        if !body.is_empty() && !body.ends_with('\n') {
            out += newline;
        }
        out += &line;
        out += newline;
    }

    out
}

/// Возвращает текст файла настроек без строк с ключом `key`; BOM и переводы строк сохраняются.
pub fn unset(text: &str, key: &str) -> String {
    let kept_lines = text.split_inclusive('\n').filter(|piece| {
        let content = piece.trim_start_matches('\u{feff}');
        let is_key_line = content
            .split_once('=')
            .is_some_and(|(name, _)| name.trim() == key);
        !is_key_line
    });
    let mut out: String = kept_lines.collect();
    if text.starts_with('\u{feff}') && !out.starts_with('\u{feff}') {
        out.insert(0, '\u{feff}');
    }

    out
}

/// Отрезает от значения комментарий. Он начинается с решётки после пробела или таба, а решётка в
/// начале значения - это запись цвета, если за ней нет пробела. В кавычках, которые закрыты,
/// решётка - часть значения.
fn strip_comment(value: &str) -> &str {
    if value == "#" || value.starts_with("# ") || value.starts_with("#\t") {
        return "";
    }
    let mut index = 0;
    while let Some(offset) = value[index..].find(['#', '"', '\'']) {
        index += offset;
        match value.as_bytes()[index] {
            b'#' if value[..index].ends_with([' ', '\t']) => return value[..index].trim_end(),
            b'#' => {}
            quote => index += quoted_len(&value[index + 1..], quote as char).unwrap_or(0),
        }
        index += 1;
    }

    value
}

/// Длина текста в кавычках вместе с закрывающей; `text` начинается за открывающей. `None` - кавычка
/// не закрыта. В двойных кавычках `\` убирает смысл следующего знака, как в оболочке.
fn quoted_len(text: &str, quote: char) -> Option<usize> {
    let mut is_escaped = false;
    let end = text.char_indices().find(|&(_, char)| {
        let is_end = char == quote && !is_escaped;
        is_escaped = char == '\\' && quote == '"' && !is_escaped;

        is_end
    });

    end.map(|(index, _)| index + 1)
}

/// Комментарий строки `line` вида `ключ = значение` вместе с пробелами перед ним.
fn comment_tail(line: &str) -> &str {
    let value = line
        .split_once('=')
        .map_or("", |(_, value)| value)
        .trim_start();

    &value[strip_comment(value).len()..]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::PackageName;
    use crate::text::UiLanguage;

    #[test]
    fn plain_keys_are_known_and_applied() {
        let of = |text: &str| parse(text);
        let (settings, errors) = of(
            "checks.scope = project\nblame = on\ngitlab = git.x-y.z:80\ngit_lfs = /o p/git-lfs\n",
        );
        assert!(errors.is_empty() && settings.unknown_keys.is_empty());
        assert!(settings.whole_project);
        assert_eq!(settings.gitlab, "git.x-y.z:80");
        assert_eq!(settings.git_lfs, "/o p/git-lfs");
        assert!(!of("checks.scope = changed\n").0.whole_project);
        for bad in ["checks.scope = x\n", "gitlab = -x\n", "gitlab = a/b\n"] {
            assert_eq!(of(bad).1.len(), 1, "{bad}");
        }
    }

    #[test]
    fn code_font_is_kept_by_name_and_the_built_in_is_the_default() {
        let settings = Settings::default();
        assert_eq!(
            (&*settings.code_font, settings.ligatures),
            (BUILT_IN_CODE_FONT, false)
        );
        let (settings, problems) = parse("code_font = Fira Code # любимый\nligatures = on\n");
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(
            (&*settings.code_font, settings.ligatures),
            ("Fira Code", true)
        );
        assert_eq!(parse("code_font =\n").0.code_font, BUILT_IN_CODE_FONT);
        assert_eq!(parse("ligatures = да\n").1.len(), 1);
    }

    #[test]
    fn code_size_steps_by_a_point_within_limits() {
        let (min, max) = (*FONT_SIZES.start(), *FONT_SIZES.end());
        assert_eq!(code_size(13.0, 1), 14.0);
        assert_eq!(code_size(13.0, -1), 12.0);
        assert_eq!(code_size(12.7, 1), 14.0);
        assert_eq!(code_size(min, -1), min);
        assert_eq!(code_size(max, 3), max);
        assert_eq!(code_size(max - 1.0, 5), max);
    }

    #[test]
    fn comment_starts_only_after_a_space() {
        assert_eq!(strip_comment("grep -c '#x' # счёт"), "grep -c '#x'");
        assert_eq!(strip_comment("a#b"), "a#b");
        assert_eq!(strip_comment("value\t# заметка"), "value");
    }

    #[test]
    fn hash_in_quotes_is_not_a_comment() {
        let command = r#"grep --regexp "a #b" 'c # d'"#;
        assert_eq!(strip_comment(&format!("{command} # \"e")), command);
        let settings = parse(&format!("check.own = {command}\n")).0;
        assert_eq!(settings.checks[0].command, command);
        assert_eq!(strip_comment(r#"echo "a\" # b" # c"#), r#"echo "a\" # b""#);
        // Незакрытая кавычка комментарий не прячет.
        assert_eq!(strip_comment("echo don't # c"), "echo don't");
    }

    #[test]
    fn new_value_wins_over_repeated_lines_and_keeps_the_comment() {
        let text = "theme = dark  # вечером\nblame = on\n theme=light\ntheme = x";
        let changed = set(text, "theme", "forest");
        assert_eq!(changed, "theme = forest  # вечером\nblame = on\n");
        assert_eq!(parse(&changed).0.theme_name, "forest");
        assert_eq!(
            set(
                "color.cursor = #ff0000 # красный\r\n",
                "color.cursor",
                "#00ff00"
            ),
            "color.cursor = #00ff00 # красный\r\n"
        );
    }

    #[test]
    fn template_is_the_default_settings() {
        for language in [UiLanguage::Russian, UiLanguage::English] {
            let template = template_in(language);
            assert_eq!(parse(template), (Settings::default(), Vec::new()));
        }
        assert_eq!(parse(""), (Settings::default(), Vec::new()));
    }

    /// Проверки и подсказки в образце названы, а каждый названный в нём цвет есть в теме.
    #[test]
    fn template_names_checks_hints_and_known_colors() {
        for language in [UiLanguage::Russian, UiLanguage::English] {
            let template = template_in(language);
            for key in [
                "\ninlay_hints = on\n",
                "\n# check.my-rule.files =",
                "\n# check.my-rule.enabled = off\n",
            ] {
                assert!(template.contains(key), "{language:?}: {key}");
            }
            let colors = (template.split("#rrggbb:\n").nth(1).unwrap().lines())
                .take_while(|line| line.ends_with(','))
                .flat_map(|line| line.trim_start_matches('#').split(','))
                .map(|name| name.rsplit(' ').next().unwrap())
                .filter(|name| !name.is_empty());
            let mut theme = Theme::DARK;
            for name in colors {
                assert!(theme.color(name).is_some(), "{language:?}: {name}");
            }
        }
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
    fn color_of_a_scope_is_for_the_scopes_inside_it() {
        let scope_color = |text: &str, scope| {
            let mut theme = parse(text).0.theme;

            *theme.color(scope).unwrap()
        };
        let keyword = "color.keyword = #ff0000\n";
        for scope in ["keyword", "keyword.control", "keyword.control.return"] {
            assert_eq!(scope_color(keyword, scope), 0xff0000, "{scope}");
        }
        assert_eq!(scope_color(keyword, "string"), scope_color("", "string"));
        // Свой цвет важнее общего, хотя записан раньше.
        let text = format!("color.keyword.control = #00ff00\n{keyword}");
        assert_eq!(scope_color(&text, "keyword.control"), 0x00ff00);
        assert_eq!(scope_color(&text, "keyword.control.return"), 0x00ff00);
        assert_eq!(scope_color(&text, "keyword.function"), 0xff0000);
        // `property` - короткое имя `variable.other.member`, и общий цвет его не закрывает.
        let text = "color.property = #00ff00\ncolor.variable = #ff0000\n";
        assert_eq!(scope_color(text, "variable.other.member"), 0x00ff00);
    }

    #[test]
    fn indentation_is_read_for_all_languages_and_for_one() {
        let (settings, problems) = parse(
            "indent = 2\ntab_width = 8\nindent.go = tab\ntab_width.go = 3\nindent.rust = auto\n\
             indent = 0\ntab_width = x\nindent.cobol = 2\n",
        );

        let layer = |style, size, tab_width| IndentationLayer {
            style,
            size,
            tab_width,
        };
        let spaces = Some(IndentStyle::Spaces);
        assert_eq!(settings.indentation, layer(spaces, Some(2), Some(8)));
        let of_language = |language: Language| settings.language_indentation[language.module()];
        let of_file = |language| of_language(language).over(settings.indentation);
        let go = layer(Some(IndentStyle::Tabs), None, Some(3));
        assert_eq!(of_language(Language::Go).layer, go);
        // `auto` перекрывает общий отступ, но не ширину таба.
        assert_eq!(of_file(Language::Rust), layer(None, None, Some(8)));
        assert_eq!(of_file(Language::Php), settings.indentation);
        assert_eq!(
            problems,
            [
                "настройки, строка 6: отступ \"0\" - не auto, tab или число от 1 до 16",
                "настройки, строка 7: ширина таба \"x\" не число от 1 до 16",
            ]
        );
        assert_eq!(
            settings.unknown_keys,
            ["настройки, строка 8: нет модуля языка \"cobol\""]
        );
    }

    #[test]
    fn language_modules_are_switched_by_name() {
        let (settings, problems) = parse(
            "language.php = off\nlanguage.rust = on # да\nlanguage.cobol = on\nlanguage.html = maybe\n",
        );

        assert!(!settings.languages[0]);
        assert!(settings.languages[1..].iter().all(|&is_on| is_on));
        assert_eq!(
            problems,
            ["настройки, строка 4: модуль языка включается словом on или off, а не \"maybe\""]
        );
        assert_eq!(
            settings.unknown_keys,
            ["настройки, строка 3: нет модуля языка \"cobol\""]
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

        assert_eq!(settings.servers[0].command, "node /x/i.js --stdio");
        assert_eq!(settings.servers[3], ServerOverride::default());
        assert_eq!(settings.servers[1], ServerOverride::default());
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(
            settings.unknown_keys,
            ["настройки, строка 3: нет модуля языка \"cobol\""]
        );
    }

    #[test]
    fn server_entry_is_read_from_its_keys() {
        let text = "server.python = pylsp\nserver.python.install = package python3-pylsp\n\
                    server.python.name = pylsp\nserver.go.install = npm\nserver.go.port = 1\n";
        let (settings, problems) = parse(text);
        let python = &settings.servers[crate::lsp::registry::module("python").unwrap()];
        let expected = ServerOverride {
            command: "pylsp".into(),
            install: Some(Install::Package(vec![PackageName::of_this_system(
                "python3-pylsp",
            )])),
            name: "pylsp".into(),
        };
        assert_eq!(*python, expected);
        assert_eq!(
            problems,
            [Phrase::SettingsLine {
                line: 4,
                problem: &Phrase::BadServerInstall(&"npm"),
            }
            .to_string()]
        );
        assert_eq!(
            settings.unknown_keys,
            [Phrase::SettingsLine {
                line: 5,
                problem: &Phrase::NoSetting(&"server.go.port"),
            }
            .to_string()]
        );
    }

    #[test]
    fn set_replaces_the_line_of_the_key_or_adds_one() {
        let text = "# тема\ntheme = dark # так\n# font_size = 9\n";

        assert_eq!(
            set(text, "theme", "sand"),
            "# тема\ntheme = sand # так\n# font_size = 9\n"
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
        assert!(!parse(&set(template(), "language.php", "off")).0.languages[0]);
        assert_eq!(
            parse(&set(template(), "theme", "forest")).0.theme_name,
            "forest"
        );
    }

    #[test]
    fn keys_are_read_and_bad_lines_are_skipped() {
        use pepe_ui::keys::{KeyAction, KeyName, Mods, Shortcut};

        let (settings, problems) = parse(
            "key.edit.duplicate = alt+d, Ctrl+Shift+D # своё\nkey.code.signature = none\n\
             key.edit.nope = Ctrl+Q\nkey.find.file = Ctrl+Д\nkey.settings.open = Ctrl+\n\
             key.list.up = Alt+K\nkey.find.file = Q\nkey.view.wrap = Alt+D\n\
             key.tree.new_file = Left\n",
        );

        let keymap = &settings.keymap;
        let alt_d = Shortcut::new(Mods::ALT, KeyName::Letter(b'D'));
        assert_eq!(keymap.shortcuts(KeyAction::EditDuplicate)[0], alt_d);
        assert_eq!(keymap.shortcuts(KeyAction::CodeSignature), []);
        assert!(!keymap.is_changed(KeyAction::ViewWrap) && !keymap.is_changed(KeyAction::FindFile));
        assert_eq!(
            problems,
            [
                "настройки, строка 4: сочетание \"Ctrl+Д\" не распознано: знаки - именами, буквы - латиницей",
                "настройки, строка 5: сочетание \"Ctrl+\" не распознано: знаки - именами, буквы - латиницей",
                "настройки, строка 6: действие \"Строка выше\" неизменяемо",
                "настройки, строка 7: Q набирает текст везде: нужен Ctrl, Alt или Super",
                "настройки, строка 8: Alt+D у двух действий в редакторе: \"Дублировать строку\" \
                 и \"Перенос строк\", работает \"Дублировать строку\"",
                "настройки, строка 9: ← в дереве неизменяемо",
            ]
        );
        assert_eq!(
            settings.unknown_keys,
            ["настройки, строка 3: нет действия \"edit.nope\""]
        );
    }

    #[test]
    fn unset_removes_every_line_of_the_key() {
        let text = "\u{feff}key.a = 1\r\ntheme = dark\r\nkey.a=2\r\n# key.a = 3\r\n";
        assert_eq!(
            unset(text, "key.a"),
            "\u{feff}theme = dark\r\n# key.a = 3\r\n"
        );
        assert_eq!(unset("theme = dark\nkey.a = 1", "key.a"), "theme = dark\n");
        assert_eq!(unset("theme = dark\n", "key.a"), "theme = dark\n");
        let new_text = set(&unset(template(), "theme"), "key.edit.duplicate", "Alt+D");
        assert_eq!(parse(&new_text).1, Vec::<String>::new());
    }

    #[test]
    fn lines_that_make_no_sense_are_reported_and_skipped() {
        let (settings, problems) = parse(
            "theme = neon\nfont_size = 99\nwat = 1\nпросто слова\ncolor.nose = #000000\n\
             color.text = red\nfont_size = 16\ncolor.dim = #+12345\ncheck.x.speed = 1\n",
        );

        assert_eq!(settings.theme, Theme::DARK);
        assert_eq!(settings.zoom, 16.0 / FONT_SIZE);
        assert_eq!(
            problems,
            [
                "настройки, строка 1: нет темы \"neon\"",
                &format!(
                    "настройки, строка 2: размер шрифта \"99\" не число от {} до {}",
                    FONT_SIZES.start(),
                    FONT_SIZES.end()
                ),
                "настройки, строка 4: нет знака равенства",
                "настройки, строка 6: цвет \"red\" не в виде #rrggbb",
                "настройки, строка 8: цвет \"#+12345\" не в виде #rrggbb",
            ]
        );
        assert_eq!(
            settings.unknown_keys,
            [
                "настройки, строка 3: нет настройки \"wat\"",
                "настройки, строка 5: нет цвета \"nose\"",
                "настройки, строка 9: у проверки нет настройки \"speed\"",
            ]
        );
    }

    #[test]
    fn host_is_taken_out_of_an_address() {
        for text in [
            "git.x.ru",
            " git.x.ru/ ",
            "https://git.x.ru/a/b",
            "ssh://git.x.ru",
        ] {
            assert_eq!(typed_host(text), Some("git.x.ru"), "{text}");
        }
        assert_eq!(typed_host("https://git.x.ru:8443"), Some("git.x.ru:8443"));
        assert_eq!(typed_host(""), Some(""));
        assert_eq!(typed_host("git x"), None);
    }

    /// Значение стёрли, а комментарий строки остался: он не становится значением.
    #[test]
    fn cleared_value_leaves_its_comment_a_comment() {
        for comment in ["# рабочий", "#рабочий"] {
            let text = set(
                &format!("gitlab = git.example.ru {comment}\n"),
                "gitlab",
                "",
            );
            assert!(text.contains("рабочий"), "{text}");
            let (settings, errors) = parse(&text);
            assert_eq!(settings.gitlab, "", "{text}");
            assert!(errors.is_empty(), "{errors:?}");
        }
        assert_eq!(strip_comment("#c0ffee # кофе"), "#c0ffee");
    }
}
