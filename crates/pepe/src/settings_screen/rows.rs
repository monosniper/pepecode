//! Строит строки разделов экрана настроек с нынешними значениями и определяет, что сделает
//! выбранная строка.

use pepe_lib::{
    config::settings::{self, Settings, SettingsScope},
    format::FormatSource,
    infra::util::quoted_words,
    keymap::Gesture,
    lang::languages::FORMATTERS,
    lsp::registry::{self, has_server},
    platform::shell,
};
use pepe_ui::{
    draw::{
        BUILT_IN_CODE_FONT, CodeFontStatus, FONT_SIZE,
        parts::{Card, Control, SelectValue, SettingRow, theme_cards},
    },
    keys::KeyAction,
    text::{LanguageChoice, Phrase, UiText, shown, t},
    theme,
};

use super::rules::RuleId;
use crate::{
    config::view::{Language, format_source},
    servers::view::{LanguageServerView, ServerState},
};

/// Разделы по порядку.
pub(super) const SECTIONS: [UiText; 7] = [
    UiText::SectionView,
    UiText::SectionKeys,
    UiText::SectionLanguages,
    UiText::SectionConnections,
    UiText::SectionChecks,
    UiText::SectionEnvironment,
    UiText::SectionAbout,
];
pub(super) const VIEW: usize = 0;
pub(super) const KEYS: usize = 1;
pub(super) const LANGUAGES: usize = 2;
pub(super) const CONNECTIONS: usize = 3;
pub(super) const CHECKS: usize = 4;
pub(super) const ENVIRONMENT: usize = 5;
pub(super) const ABOUT: usize = 6;

/// Что делает строка настроек.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum RowAction {
    Theme,
    SyntaxStyle,
    FontSize,
    CodeSize,
    CodeFont,
    Ligatures,
    OpenSettings,
    Wrap,
    Inlays,
    Invisibles,
    ChangedFolders,
    UiLanguage,
    Language(usize),
    /// Раскрыть или свернуть форматирование модуля языка.
    Format(usize),
    FormatSource(usize),
    /// Программа, которой форматируется язык.
    Formatter(usize),
    FormatOnSave(usize),
    Gitlab,
    GitlabToken,
    /// Забыть токен и узел GitLab из настроек.
    Disconnect,
    /// Проверить подключение к GitLab.
    CheckGitlab,
    /// Проверить подключение к GitHub.
    CheckGithub,
    /// Открыть страницу GitLab, где создают токен.
    CreateToken,
    /// Поставить программу связки ключей.
    InstallKeyring,
    Scope,
    /// Включить или выключить проверку с этим номером.
    CheckSwitch(usize),
    /// Открыть код проверки с этим номером.
    CheckCode(usize),
    AddCheck,
    /// Кнопка строки обновления: что она делает, решает его состояние.
    Update,
    CheckUpdates,
    Changelog,
    SourceCode,
    /// Показать правила "шаблон пути → язык" проекта или общие.
    RuleScope,
    /// Записанное правило с этим номером или новое: Enter правит его шаблон.
    Rule(RuleId),
    AddRule,
    /// Открыть файл, где лежат показанные правила.
    RulesFile,
    /// Строка раздела "Окружение": её действие выполняет `Requirements`.
    Requirement,
    /// Строка только сообщает.
    Nothing,
}

impl RowAction {
    /// Есть ли у строки значение, которое меняют стрелками; у прочих строк - кнопка.
    pub(super) fn has_value(self) -> bool {
        !matches!(
            self,
            RowAction::OpenSettings
                | RowAction::Gitlab
                | RowAction::GitlabToken
                | RowAction::Disconnect
                | RowAction::CheckGitlab
                | RowAction::CheckGithub
                | RowAction::CreateToken
                | RowAction::InstallKeyring
                | RowAction::CheckCode(_)
                | RowAction::AddCheck
                | RowAction::Update
                | RowAction::Changelog
                | RowAction::SourceCode
                | RowAction::Rule(_)
                | RowAction::AddRule
                | RowAction::RulesFile
                | RowAction::Requirement
                | RowAction::Nothing
        )
    }
}

/// Данные, которых нет в настройках: подписи клавиш, состояние серверов по модулям. Действия строк
/// от них не зависят.
pub(super) struct RowInputs<'a> {
    pub(super) key_label: &'a dyn Fn(KeyAction) -> String,
    pub(super) language_server: &'a dyn Fn(usize) -> Option<LanguageServerView>,
}

/// Пустые данные - когда нужны только действия или высоты строк.
pub(super) const EMPTY_INPUTS: RowInputs = RowInputs {
    key_label: &|_| String::new(),
    language_server: &|_| None,
};

/// Строки раздела `section`, у языка `expanded_format` раскрыто форматирование; строк "Окружения", "Подключений" и "О программе" здесь нет: их дают
/// `Requirements`, `connections` и `about`.
pub(super) fn rows(
    (section, expanded_format): (usize, Option<usize>),
    (settings, code_font): (&Settings, CodeFontStatus),
    cards: Option<&(String, Vec<Card>)>,
    row_inputs: &RowInputs,
) -> Vec<SettingRow<RowAction>> {
    match section {
        VIEW => view((settings, code_font), cards, row_inputs.key_label),
        LANGUAGES => {
            let mut rows = languages(settings, row_inputs.language_server, row_inputs.key_label);
            rows.extend(formats(settings, expanded_format));

            rows
        }
        CHECKS => checks(settings),
        _ => Vec::new(),
    }
}

pub(super) fn row(
    label: &str,
    caption: &str,
    control: Control,
    action: RowAction,
) -> SettingRow<RowAction> {
    SettingRow {
        label: label.to_owned(),
        caption: caption.to_owned(),
        control,
        action,
    }
}

fn group(label: &str, caption: &str) -> SettingRow<RowAction> {
    row(label, caption, Control::Group, RowAction::Nothing)
}

pub(super) fn note(text: &str) -> SettingRow<RowAction> {
    row(text, "", Control::Note, RowAction::Nothing)
}

/// Отключены ли "−" и "+" у размера шрифта `size`, если он на пределе `FONT_SIZES`.
fn size_buttons_disabled(size: f32) -> [bool; 2] {
    let sizes = settings::FONT_SIZES;

    [size <= *sizes.start(), size >= *sizes.end()]
}

/// Названия языков - на них самих: их узнают и при непонятном языке интерфейса.
fn language_name(choice: LanguageChoice) -> String {
    let name = match choice {
        LanguageChoice::System => t(UiText::LanguageOfSystem),
        LanguageChoice::Fixed(language) => language.name(),
    };

    name.to_owned()
}

fn language_index(settings: &Settings) -> usize {
    let index = (LanguageChoice::ALL.iter()).position(|choice| *choice == settings.ui_language);

    index.unwrap_or(0)
}

/// Имя шрифта кода для показа: у встроенного - с пометкой.
pub(super) fn font_label(family: &str) -> String {
    match family {
        BUILT_IN_CODE_FONT => Phrase::BuiltInFont(shown(family)).to_string(),
        family => family.to_owned(),
    }
}

/// Строки шрифта кода и его лигатур. Пока выбранного шрифта нет, лигатуры - у встроенного.
fn code_font_rows(settings: &Settings, code_font: CodeFontStatus) -> [SettingRow<RowAction>; 2] {
    let family = &settings.code_font;
    let select = SelectValue {
        text: match code_font.is_missing {
            true => Phrase::CodeFontMissing(shown(family)).to_string(),
            false => font_label(family),
        },
        is_warning: code_font.is_missing,
    };
    let (ligatures, action) = match code_font.supports_ligatures {
        true => (Control::Toggle(settings.ligatures), RowAction::Ligatures),
        false => (
            Control::LockedToggle(t(UiText::LigaturesUnsupported).into()),
            RowAction::Nothing,
        ),
    };

    [
        row(
            t(UiText::CodeFont),
            t(UiText::CodeFontNote),
            Control::Select(select),
            RowAction::CodeFont,
        ),
        row(
            t(UiText::Ligatures),
            t(UiText::LigaturesNote),
            ligatures,
            action,
        ),
    ]
}

fn view(
    (settings, code_font): (&Settings, CodeFontStatus),
    style_cards: Option<&(String, Vec<Card>)>,
    key_label: &dyn Fn(KeyAction) -> String,
) -> Vec<SettingRow<RowAction>> {
    let cards = theme_cards();
    let theme_index = theme::NAMES
        .iter()
        .position(|name| *name == settings.theme_name);
    let size = interface_font_size(settings);
    let current_style_cards = style_cards
        .filter(|(theme, _)| *theme == settings.theme_name)
        .map_or_else(Vec::new, |(_, cards)| cards.clone());
    let style_index = (theme::STYLES.iter()).position(|(name, _)| *name == settings.syntax_name);
    let [font_row, ligatures_row] = code_font_rows(settings, code_font);
    vec![
        group(t(UiText::Theme), ""),
        row(
            "",
            "",
            Control::Cards(cards, theme_index.unwrap_or(0)),
            RowAction::Theme,
        ),
        group(t(UiText::HighlightStyle), t(UiText::OverAnyTheme)),
        row(
            "",
            "",
            Control::Cards(current_style_cards, style_index.unwrap_or(0)),
            RowAction::SyntaxStyle,
        ),
        group(t(UiText::LanguageGroup), ""),
        row(
            t(UiText::InterfaceLanguage),
            "",
            Control::Segments(
                LanguageChoice::ALL.map(language_name).into(),
                language_index(settings),
            ),
            RowAction::UiLanguage,
        ),
        group(t(UiText::Font), ""),
        row(
            t(UiText::FontSize),
            t(UiText::FontSizeNote),
            Control::Stepper(size.to_string(), size_buttons_disabled(size)),
            RowAction::FontSize,
        ),
        row(
            t(UiText::CodeSize),
            &Phrase::CodeSizeNote {
                wheel: shown(Gesture::CodeSize.mods()),
                reset: shown(key_label(KeyAction::CodeSizeReset)),
            }
            .to_string(),
            Control::Stepper(
                settings.code_size().to_string(),
                size_buttons_disabled(settings.code_size()),
            ),
            RowAction::CodeSize,
        ),
        font_row,
        ligatures_row,
        row(
            t(UiText::OwnColors),
            t(UiText::OwnColorsNote),
            Control::Button(t(UiText::OpenFile).into()),
            RowAction::OpenSettings,
        ),
        group(t(UiText::EditorGroup), ""),
        row(
            t(UiText::WrapSetting),
            &Phrase::WrapNote(shown(key_label(KeyAction::ViewWrap))).to_string(),
            Control::Toggle(settings.wrap),
            RowAction::Wrap,
        ),
        row(
            t(UiText::InlayHints),
            t(UiText::InlayHintsNote),
            Control::Toggle(settings.inlays),
            RowAction::Inlays,
        ),
        row(
            t(UiText::ChangedFolders),
            t(UiText::ChangedFoldersNote),
            Control::Toggle(settings.changed_folders),
            RowAction::ChangedFolders,
        ),
        row(
            t(UiText::InvisibleCharacters),
            t(UiText::InvisibleCharactersNote),
            Control::Toggle(settings.invisibles),
            RowAction::Invisibles,
        ),
    ]
}

fn language_state(is_enabled: bool, server: Option<LanguageServerView>) -> &'static str {
    match (is_enabled, server.map(|server| server.state)) {
        (false, _) => t(UiText::LanguageOff),
        (_, Some(ServerState::Preparing)) => t(UiText::PreparingServer),
        (_, Some(ServerState::Absent)) => t(UiText::HighlightOnlyState),
        (_, Some(ServerState::Running)) => t(UiText::ServerRunning),
        (_, Some(ServerState::Waits) | None) => t(UiText::ServerWithFirstFile),
    }
}

/// Строки языков с сервером: у языка без сервера настроек нет.
fn languages(
    settings: &Settings,
    language_server: &dyn Fn(usize) -> Option<LanguageServerView>,
    key_label: &dyn Fn(KeyAction) -> String,
) -> Vec<SettingRow<RowAction>> {
    let language_row = |module: usize| {
        let is_enabled = settings.languages[module];
        let state = language_state(is_enabled, language_server(module));

        row(
            Language::MODULES[module],
            state,
            Control::Tile(is_enabled),
            RowAction::Language(module),
        )
    };
    let served_modules =
        (0..Language::MODULES.len()).filter(|&module| has_server(module, &settings.servers));
    let mut rows = vec![group(t(UiText::WithServer), t(UiText::WithServerNote))];
    rows.extend(served_modules.map(language_row));
    let description = Phrase::ServerGives {
        definition: shown(key_label(KeyAction::CodeDefinition)),
        implementation: shown(key_label(KeyAction::CodeImplementation)),
        usages: shown(key_label(KeyAction::CodeUsages)),
    };
    rows.push(note(&description.to_string()));
    rows.push(note(t(UiText::ServerInstalled)));

    rows
}

fn module_language(module: usize) -> Language {
    Language::TABLE[module].0
}

/// Чем форматируется модуль языка `module`; `None` - нечем.
fn source_of(module: usize, settings: &Settings) -> Option<FormatSource> {
    format_source(
        module_language(module),
        &settings.formats[module],
        &settings.servers,
    )
}

/// Номер сегмента источника: сервер, программа или выключено. Язык, который нечем форматировать,
/// показан выключенным.
fn source_segment(source: Option<&FormatSource>) -> usize {
    match source {
        Some(FormatSource::Server) => 0,
        Some(FormatSource::Program(_) | FormatSource::Command(_)) => 1,
        Some(FormatSource::Off) | None => 2,
    }
}

/// Номер сегмента программы; своя команда - последний.
fn formatter_segment(source: &FormatSource) -> usize {
    let index = (FORMATTERS.iter()).position(|program| *source == FormatSource::Program(program));

    index.unwrap_or(FORMATTERS.len())
}

/// Форматирование по модулям языков: чем форматируется каждый, а у раскрытого - выбор источника,
/// программы и форматирование при сохранении.
fn formats(settings: &Settings, expanded_module: Option<usize>) -> Vec<SettingRow<RowAction>> {
    let mut rows = vec![group(t(UiText::Formatting), t(UiText::FormattingNote))];
    for (module, &name) in Language::MODULES.iter().enumerate() {
        let source = source_of(module, settings);
        let on_save = settings.formats[module].on_save;
        let caption = match &source {
            None => t(UiText::NoFormat).to_owned(),
            Some(FormatSource::Off) => t(UiText::FormatTurnedOff).to_owned(),
            Some(source) => {
                let server = || registry::entry(module, &settings.servers).map(|it| it.name);
                let program = source.program_name().or_else(server);
                let by = Phrase::FormatBy(shown(program.unwrap_or_default())).to_string();

                match on_save {
                    true => format!("{by} · {}", t(UiText::OnSave)),
                    false => by,
                }
            }
        };
        let is_expanded = expanded_module == Some(module);
        let button = if is_expanded {
            UiText::Collapse
        } else {
            UiText::SetUp
        };
        let button = Control::Button(t(button).into());
        rows.push(row(name, &caption, button, RowAction::Format(module)));
        if !is_expanded {
            continue;
        }
        let sources = [
            UiText::FormatByServer,
            UiText::FormatByProgram,
            UiText::FormatOff,
        ];
        let sources = sources.map(|text| t(text).to_owned()).into();
        rows.push(row(
            t(UiText::FormatSourceLabel),
            "",
            Control::Segments(sources, source_segment(source.as_ref())),
            RowAction::FormatSource(module),
        ));
        if let Some(source) = source.filter(|source| source_segment(Some(source)) == 1) {
            let mut names: Vec<String> = (FORMATTERS.iter())
                .map(|program| program.name.to_owned())
                .collect();
            names.push(t(UiText::OwnCommand).into());
            rows.push(row(
                t(UiText::FormatterChoice),
                "",
                Control::Segments(names, formatter_segment(&source)),
                RowAction::Formatter(module),
            ));
        }
        rows.push(row(
            t(UiText::FormatOnSave),
            "",
            Control::Toggle(on_save),
            RowAction::FormatOnSave(module),
        ));
    }
    rows.push(note(t(UiText::FormatPlacesNote)));

    rows
}

/// Размер шрифта интерфейса. В настройках он бывает дробным, а масштаб хранит его неточно.
fn interface_font_size(settings: &Settings) -> f32 {
    (settings.zoom * FONT_SIZE * 100.0).round() / 100.0
}

/// Программы, которые сами исполняют скрипт - первое слово без ключа.
const INTERPRETERS: [&str; 6] = ["node", "php", "python", "python3", "ruby", "perl"];

/// Расширения файлов, которые выполняет интерпретатор.
const SCRIPTS: [&str; 13] = [
    ".php", ".sh", ".bash", ".zsh", ".py", ".rb", ".pl", ".js", ".mjs", ".cjs", ".ts", ".mts",
    ".cts",
];

/// Путь к скрипту проверки в её команде - первое слово с расширением скрипта, кроме ключей и их
/// значений: в них называют настройки.
pub(super) fn script(command: &str) -> Option<String> {
    (quoted_words(command, ";&|\n").iter()).find_map(|words| script_of(words))
}

/// Скрипт простой команды из слов `words`.
fn script_of(words: &[String]) -> Option<String> {
    let name = |word: &String| word.rsplit('/').next().unwrap_or_default().to_owned();
    let is_script = |word: &str| {
        let is_setting = word.starts_with('-') || word.contains('=');

        !is_setting && SCRIPTS.iter().any(|extension| word.ends_with(extension))
    };
    // Слово за ключом `-c` оболочки - ещё одна команда, если оболочке не назван файл. Сама оболочка
    // бывает и не первым словом: `timeout 60 bash -c`.
    let shell_index = (words.iter()).position(|word| shell::is_shell(&name(word)));
    if let Some(shell_index) = shell_index
        && let Some(command) = shell::nested_command(&words[shell_index + 1..])
    {
        return script(command);
    }
    // За ключом `--имя` без знака равенства и за `-c` стоит его значение.
    let is_value = |index: usize| {
        let previous = index.checked_sub(1).map_or("", |index| &words[index]);
        let is_long = previous.len() > 2 && previous.starts_with("--") && !previous.contains('=');

        is_long || previous == "-c"
    };
    let mut indexes = 0..words.len();
    let index = indexes.find(|&index| is_script(&words[index]) && !is_value(index));
    // Ключ `--имя` бывает и без значения: тогда за ним стоит сам скрипт. Исполняет его программа,
    // которая, как и оболочка, бывает не первой.
    let after_flags = || {
        let is_interpreter = |word: &String| INTERPRETERS.contains(&&*name(word));
        let program_index = (shell_index.into_iter())
            .chain(words.iter().position(is_interpreter))
            .min()?;
        let is_word = |index: &usize| !words[*index].starts_with('-');
        let first_word = (program_index + 1..words.len()).find(is_word)?;

        is_script(&words[first_word]).then_some(first_word)
    };

    index.or_else(after_flags).map(|index| words[index].clone())
}

fn checks(settings: &Settings) -> Vec<SettingRow<RowAction>> {
    let segments = vec![
        t(UiText::ChangedLines).to_owned(),
        t(UiText::WholeProject).to_owned(),
    ];
    let mut rows = vec![
        group(t(UiText::WhenAndWhat), ""),
        row(
            t(UiText::WhatToCheck),
            t(UiText::WhatToCheckNote),
            Control::Segments(segments, usize::from(settings.whole_project)),
            RowAction::Scope,
        ),
        group(t(UiText::SectionChecks), t(UiText::ChecksNote)),
    ];
    for (number, check) in settings.checks.iter().enumerate() {
        let files = match check.extensions.is_empty() {
            true => t(UiText::AnyFiles).to_owned(),
            false => check
                .extensions
                .iter()
                .map(|extension| format!("*.{extension}"))
                .collect::<Vec<_>>()
                .join(", "),
        };
        let code = script(&check.command).unwrap_or_else(|| check.command.clone());
        rows.push(row(
            &check.name,
            &format!("{files} · {code}"),
            Control::Toggle(check.enabled),
            RowAction::CheckSwitch(number),
        ));
        rows.push(row(
            &Phrase::CheckCode(shown(&check.name)).to_string(),
            &code,
            Control::Button(t(UiText::OpenButton).into()),
            RowAction::CheckCode(number),
        ));
    }
    if let Some(sample) = shell::CHECK_SAMPLE {
        rows.push(row(
            t(UiText::NewCheck),
            t(sample.note),
            Control::Button(t(UiText::Add).into()),
            RowAction::AddCheck,
        ));
    }
    rows.push(note(t(UiText::ChecksMarks)));
    rows.push(note(t(UiText::ChecksInSettings)));

    rows
}

/// Что сделать по действию строки настроек.
#[derive(Debug, PartialEq)]
pub(super) enum RowEffect {
    /// Записать значение ключа.
    Store(String, String),
    OpenSettings,
    /// Раскрыть список шрифтов кода.
    ChooseCodeFont,
    /// Раскрыть или свернуть форматирование модуля языка.
    ToggleFormat(usize),
    /// Открыть поле узла GitLab с нынешним значением.
    EditGitlab,
    /// Открыть пустое поле токена.
    EditToken,
    Disconnect,
    CheckGitlab,
    CheckGithub,
    CreateToken,
    InstallKeyring,
    /// Открыть скрипт проверки по этому пути; `None` - в команде нет скрипта.
    CheckCode(Option<String>),
    AddCheck,
    /// Нажать кнопку строки обновления.
    Update,
    Changelog,
    SourceCode,
    /// Показать правила проекта или общие; `None` - не те, что показаны.
    SwitchRules(Option<SettingsScope>),
    EditRule(RuleId),
    AddRule,
    OpenRulesFile,
    Nothing,
}

/// Что сделать по действию `action`: записать значение на `step` дальше нынешнего (или карточки
/// `card`) либо выполнить само действие.
pub(super) fn row_effect(
    action: RowAction,
    step: isize,
    card: Option<usize>,
    settings: &Settings,
) -> RowEffect {
    let toggled_value = |is_on: bool| if is_on { "off" } else { "on" }.to_owned();
    let next_name = |names: &[&str], current: &str| {
        let index = names.iter().position(|name| *name == current).unwrap_or(0);
        let next_index = (index as isize + step).rem_euclid(names.len() as isize) as usize;

        names[card.unwrap_or(next_index)].to_owned()
    };
    let (key, value) = match action {
        RowAction::Theme => (
            "theme".to_owned(),
            next_name(&theme::NAMES, &settings.theme_name),
        ),
        RowAction::SyntaxStyle => {
            let names: Vec<&str> = theme::STYLES.iter().map(|(name, _)| *name).collect();

            (
                "syntax".to_owned(),
                next_name(&names, &settings.syntax_name),
            )
        }
        RowAction::UiLanguage => {
            let ids = LanguageChoice::ALL.map(LanguageChoice::id);

            (
                "ui_language".to_owned(),
                next_name(&ids, settings.ui_language.id()),
            )
        }
        RowAction::FontSize | RowAction::CodeSize => {
            let (key, current_size) = match action {
                RowAction::FontSize => ("font_size", interface_font_size(settings)),
                _ => ("code_size", settings.code_size()),
            };
            let size = current_size + step as f32;
            let size = size.clamp(*settings::FONT_SIZES.start(), *settings::FONT_SIZES.end());

            (key.into(), size.to_string())
        }
        RowAction::CheckUpdates => (
            "check_updates".into(),
            toggled_value(settings.check_updates),
        ),
        RowAction::CodeFont => return RowEffect::ChooseCodeFont,
        RowAction::Ligatures => ("ligatures".into(), toggled_value(settings.ligatures)),
        RowAction::Wrap => ("wrap".into(), toggled_value(settings.wrap)),
        RowAction::Inlays => ("inlay_hints".into(), toggled_value(settings.inlays)),
        RowAction::Invisibles => (
            "invisible_characters".into(),
            toggled_value(settings.invisibles),
        ),
        RowAction::ChangedFolders => (
            "changed_folders".into(),
            toggled_value(settings.changed_folders),
        ),
        RowAction::Language(module) => (
            format!("language.{}", Language::MODULES[module]),
            toggled_value(settings.languages[module]),
        ),
        RowAction::Format(module) => return RowEffect::ToggleFormat(module),
        RowAction::FormatSource(module) => {
            let source = source_of(module, settings);
            // Своя команда записана в том же ключе: шаг стёр бы её, а набрать её заново негде.
            if card.is_none() && matches!(source, Some(FormatSource::Command(_))) {
                return RowEffect::OpenSettings;
            }
            let current = source_segment(source.as_ref());
            let has_server = has_server(module, &settings.servers);
            let has_program = module_language(module).formatter().is_some();
            let has_source = |segment: &usize| [has_server, has_program, true][*segment];
            // Сервер, которого у языка нет, не выбрать ничем, а без своей программы перебирать нечего:
            // её команду пишут в файле, и выбирают щелчком.
            let next = (1..=3)
                .map(|count| (current as isize + step * count).rem_euclid(3) as usize)
                .find(has_source);
            let value = match card.or(next).unwrap_or(current) {
                segment if segment == current => return RowEffect::Nothing,
                0 if !has_server => return RowEffect::Nothing,
                0 => "server",
                // Своей программы у языка нет: команду пишут в файле настроек.
                1 => match module_language(module).formatter() {
                    Some(program) => program.name,
                    None => return RowEffect::OpenSettings,
                },
                _ => "off",
            };

            (
                format!("format.{}", Language::MODULES[module]),
                value.into(),
            )
        }
        RowAction::Formatter(module) => {
            let current =
                source_of(module, settings).map_or(0, |source| formatter_segment(&source));
            // Своя команда стоит за последней программой: её выбирают щелчком, а шаг её не стирает.
            let count = FORMATTERS.len();
            let next = match current < count {
                true => (current as isize + step).rem_euclid(count as isize) as usize,
                false => count,
            };
            let Some(program) = FORMATTERS.get(card.unwrap_or(next)) else {
                return RowEffect::OpenSettings;
            };

            (
                format!("format.{}", Language::MODULES[module]),
                program.name.into(),
            )
        }
        RowAction::FormatOnSave(module) => (
            format!("format_on_save.{}", Language::MODULES[module]),
            toggled_value(settings.formats[module].on_save),
        ),
        RowAction::Scope => {
            let is_whole_project = card.map_or(!settings.whole_project, |segment| segment == 1);
            let scope = if is_whole_project {
                "project"
            } else {
                "changed"
            };

            ("checks.scope".into(), scope.into())
        }
        RowAction::CheckSwitch(number) => {
            let check = &settings.checks[number];

            (
                format!("check.{}.enabled", check.name),
                toggled_value(check.enabled),
            )
        }
        RowAction::OpenSettings => return RowEffect::OpenSettings,
        RowAction::Gitlab => return RowEffect::EditGitlab,
        RowAction::GitlabToken => return RowEffect::EditToken,
        RowAction::Disconnect => return RowEffect::Disconnect,
        RowAction::CheckGitlab => return RowEffect::CheckGitlab,
        RowAction::CheckGithub => return RowEffect::CheckGithub,
        RowAction::CreateToken => return RowEffect::CreateToken,
        RowAction::InstallKeyring => return RowEffect::InstallKeyring,
        RowAction::CheckCode(number) => {
            return RowEffect::CheckCode(script(&settings.checks[number].command));
        }
        RowAction::AddCheck => return RowEffect::AddCheck,
        RowAction::Update => return RowEffect::Update,
        RowAction::Changelog => return RowEffect::Changelog,
        RowAction::SourceCode => return RowEffect::SourceCode,
        RowAction::RuleScope => {
            let scopes = [SettingsScope::Project, SettingsScope::User];

            return RowEffect::SwitchRules(card.map(|segment| scopes[segment]));
        }
        RowAction::Rule(id) => return RowEffect::EditRule(id),
        RowAction::AddRule => return RowEffect::AddRule,
        RowAction::RulesFile => return RowEffect::OpenRulesFile,
        RowAction::Requirement | RowAction::Nothing => return RowEffect::Nothing,
    };

    RowEffect::Store(key, value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pepe_ui::text::{self, UiLanguage};

    #[test]
    fn switches_flip_and_themes_step_round() {
        let settings = Settings::default();
        let toggled_value = if settings.wrap { "off" } else { "on" };
        assert_eq!(
            row_effect(RowAction::Wrap, 1, None, &settings),
            RowEffect::Store("wrap".into(), toggled_value.into())
        );
        let last_theme = theme::NAMES.len() - 1;
        assert_eq!(
            row_effect(RowAction::Theme, 1, Some(last_theme), &settings),
            RowEffect::Store("theme".into(), theme::NAMES[last_theme].into())
        );
        assert_eq!(
            row_effect(RowAction::Nothing, 1, None, &settings),
            RowEffect::Nothing
        );
    }

    /// Языки названы на них самих при любом языке интерфейса, и отмечен тот, что в настройках.
    #[test]
    fn language_row_names_the_languages_and_marks_the_chosen_one() {
        for ui_language in [UiLanguage::Russian, UiLanguage::English] {
            text::set_language(ui_language);
            for (index, choice) in LanguageChoice::ALL.into_iter().enumerate() {
                let settings = Settings {
                    ui_language: choice,
                    ..Settings::default()
                };
                let rows = rows(
                    (VIEW, None),
                    (&settings, CodeFontStatus::default()),
                    None,
                    &EMPTY_INPUTS,
                );
                let row = rows.iter().find(|row| row.action == RowAction::UiLanguage);
                let Control::Segments(names, chosen_index) = &row.unwrap().control else {
                    panic!("не переключатель");
                };
                assert_eq!(
                    names[..],
                    [t(UiText::LanguageOfSystem), "Русский", "English"]
                );
                assert_eq!(*chosen_index, index);
            }
        }
    }

    #[test]
    fn script_is_the_first_word_with_a_script_extension() {
        assert_eq!(
            script("php tools/check.php --all"),
            Some("tools/check.php".into())
        );
        assert_eq!(script("./lint.sh"), Some("./lint.sh".into()));
        assert_eq!(script("phpcs --standard=x"), None);
        // Скрипт бывает и значением ключа, но проверяет не он.
        assert_eq!(
            script("php -d auto_prepend_file=/x/bootstrap.php check.php").as_deref(),
            Some("check.php")
        );
        for command in [
            "phpstan analyse --autoload-file=x.php",
            "phpstan analyse --autoload-file x.php",
            "phpstan analyse -c phpstan.php",
            "php vendor/bin/phpstan analyse --configuration phpstan.php",
            "sh -c",
        ] {
            assert_eq!(script(command), None, "{command}");
        }
        for command in [
            "php -- check.php",
            "node --no-warnings check.php",
            "/usr/bin/node --no-warnings --require ./a.js check.php",
            "sh -c 'php check.php --all'",
            r#"bash -ec "cd x && php check.php""#,
        ] {
            assert_eq!(script(command).as_deref(), Some("check.php"), "{command}");
        }
    }

    #[test]
    fn font_size_steps_from_a_fraction() {
        let settings = settings::parse("font_size = 12.5\n").0;
        for (step, size) in [(1, "13.5"), (-1, "11.5")] {
            let effect = row_effect(RowAction::FontSize, step, None, &settings);
            let stored = RowEffect::Store("font_size".into(), size.into());
            assert_eq!(effect, stored);
        }
    }

    /// Стрелка проходит только по значениям: "своя команда" открывает файл настроек, и её выбирают
    /// щелчком.
    #[test]
    fn arrows_pass_over_the_own_command() {
        let settings = Settings::default();
        let module = Language::Typescript.module();
        let opens = |action, step, settings: &Settings| {
            row_effect(action, step, None, settings) == RowEffect::OpenSettings
        };
        for step in [-1, 1] {
            let mut settings = settings.clone();
            for formatter in &FORMATTERS {
                settings.formats[module].source = Some(FormatSource::Program(formatter));
                assert!(!opens(RowAction::Formatter(module), step, &settings));
            }
            for module in 0..Language::MODULES.len() {
                assert!(
                    !opens(RowAction::FormatSource(module), step, &settings),
                    "{module}"
                );
            }
        }
        // Своя команда от шага не пропадает, а щелчок по другому значению её заменяет.
        let mut with_command = settings.clone();
        with_command.formats[module].source = Some(FormatSource::Command("свой --ключ".into()));
        for action in [
            RowAction::Formatter(module),
            RowAction::FormatSource(module),
        ] {
            for step in [-1, 1] {
                assert!(opens(action, step, &with_command), "{action:?} {step}");
            }
            let chosen = row_effect(action, 1, Some(0), &with_command);
            assert!(matches!(chosen, RowEffect::Store(..)), "{chosen:?}");
        }
        let own_command = Some(FORMATTERS.len());
        let effect = row_effect(RowAction::Formatter(module), 1, own_command, &settings);
        assert_eq!(effect, RowEffect::OpenSettings);
    }

    /// Сервером форматирует только язык, у которого он есть: прочие его не получают ни стрелкой, ни
    /// щелчком.
    #[test]
    fn language_without_a_server_is_not_formatted_by_it() {
        let settings = Settings::default();
        let server = |module| {
            let key = format!("format.{}", Language::MODULES[module]);

            RowEffect::Store(key, "server".into())
        };
        let mut served_count = 0;
        for module in 0..Language::MODULES.len() {
            let has_server = has_server(module, &settings.servers);
            served_count += usize::from(has_server);
            let action = RowAction::FormatSource(module);
            let mut off_settings = settings.clone();
            off_settings.formats[module].source = Some(FormatSource::Off);
            let clicked = row_effect(action, 1, Some(0), &off_settings);
            let is_stepped = [-1, 1]
                .iter()
                .any(|&step| row_effect(action, step, None, &off_settings) == server(module));
            assert_eq!(clicked == server(module), has_server, "{module}");
            assert_eq!(is_stepped, has_server, "{module}");
        }
        assert!(served_count > 0 && served_count < Language::MODULES.len());
    }

    #[test]
    fn script_of_a_check_is_found_in_quotes() {
        assert_eq!(
            script(r#"bash "./check.sh" {files}"#).as_deref(),
            Some("./check.sh")
        );
        assert_eq!(
            script("sh '/мой путь/a.sh'").as_deref(),
            Some("/мой путь/a.sh")
        );
        assert_eq!(
            script(r"sh /мой\ путь/a.sh").as_deref(),
            Some("/мой путь/a.sh")
        );
        assert_eq!(script("php -l {files}"), None);
    }

    /// Скрипт находится и рядом с ключами, соседними командами и вложенной оболочкой.
    #[test]
    fn script_of_a_check_is_the_one_that_runs() {
        for (command, path) in [
            ("bash scripts/lint.sh -c phpstan.php", "scripts/lint.sh"),
            ("bash lint.sh -c", "lint.sh"),
            (r#"bash -c "php check.php; echo ok""#, "check.php"),
            ("php check.php|tee log", "check.php"),
            ("cd tools && node check.mjs", "check.mjs"),
            ("node check.cjs", "check.cjs"),
            ("deno run check.ts", "check.ts"),
            ("bash check.bash", "check.bash"),
            (r#"timeout 60 bash -ec "php check.php""#, "check.php"),
            (
                r#"nice /bin/sh -c 'python3 "мой путь/check.py" {files}'"#,
                "мой путь/check.py",
            ),
            ("timeout 60 node --no-warnings lint.js", "lint.js"),
            ("NODE_ENV=test node --no-warnings lint.js", "lint.js"),
            ("bash --login check.sh", "check.sh"),
            ("bash -ce 'php check.php'", "check.php"),
            (
                "vendor/bin/phpstan -c phpstan.php --a b.sh; sh end.sh",
                "end.sh",
            ),
        ] {
            assert_eq!(script(command).as_deref(), Some(path), "{command}");
        }
    }
}
