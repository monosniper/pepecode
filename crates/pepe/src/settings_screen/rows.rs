//! Строит строки разделов экрана настроек с нынешними значениями и определяет, что сделает
//! выбранная строка.

use pepe_lib::{
    config::settings::{self, Settings},
    keymap::Gesture,
    lsp::registry::has_server,
};
use pepe_ui::{
    draw::{
        FONT_SIZE,
        parts::{Card, Control, SettingRow, theme_cards},
    },
    keys::KeyAction,
    text::{LanguageChoice, Phrase, UiText, t},
    theme,
};

use crate::{
    config::view::Language,
    servers::view::{LanguageServerView, ServerState},
    system::{GitlabStatus, TokenStatus},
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
    OpenSettings,
    Wrap,
    Inlays,
    Invisibles,
    ChangedFolders,
    UiLanguage,
    Language(usize),
    Gitlab,
    GitlabToken,
    /// Убрать токен GitLab из связки ключей.
    ForgetToken,
    /// Проверить подключение к GitLab.
    CheckGitlab,
    /// Открыть страницу GitLab, где создают токен.
    CreateToken,
    Connectors,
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
    /// Строка раздела "Окружение": её действие выполняет `Requirements`.
    Requirement,
    /// Строка только сообщает.
    Nothing,
}

/// Данные, которых нет в настройках: подписи клавиш, состояние серверов по модулям, набранный узел
/// GitLab. Действия строк от них не зависят.
pub(super) struct RowInputs<'a> {
    pub(super) key_label: &'a dyn Fn(KeyAction) -> String,
    pub(super) language_server: &'a dyn Fn(usize) -> Option<LanguageServerView>,
    pub(super) typed_gitlab: Option<&'a str>,
    /// Подключение к GitLab; `None` - ещё не проверено.
    pub(super) gitlab: Option<&'a GitlabStatus>,
}

/// Пустые данные - когда нужны только действия или высоты строк.
pub(super) const EMPTY_INPUTS: RowInputs = RowInputs {
    key_label: &|_| String::new(),
    language_server: &|_| None,
    typed_gitlab: None,
    gitlab: None,
};

/// Строки раздела `section`; строк "Окружения" и "О программе" здесь нет: их дают `Requirements` и
/// `about`.
pub(super) fn rows(
    section: usize,
    settings: &Settings,
    (cards, report): (Option<&(String, Vec<Card>)>, &[String]),
    row_inputs: &RowInputs,
) -> Vec<SettingRow<RowAction>> {
    match section {
        VIEW => view(settings, cards, row_inputs.key_label),
        LANGUAGES => languages(settings, row_inputs.language_server, row_inputs.key_label),
        CONNECTIONS => connections(settings, row_inputs, report),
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

fn note(text: &str) -> SettingRow<RowAction> {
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

fn view(
    settings: &Settings,
    style_cards: Option<&(String, Vec<Card>)>,
    key_label: &dyn Fn(KeyAction) -> String,
) -> Vec<SettingRow<RowAction>> {
    let cards = theme_cards();
    let theme_index = theme::NAMES
        .iter()
        .position(|name| *name == settings.theme_name);
    let size = (settings.zoom * FONT_SIZE).round();
    let current_style_cards = style_cards
        .filter(|(theme, _)| *theme == settings.theme_name)
        .map_or_else(Vec::new, |(_, cards)| cards.clone());
    let style_index = (theme::STYLES.iter()).position(|(name, _)| *name == settings.syntax_name);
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
                wheel: &Gesture::CodeSize.mods(),
                reset: &key_label(KeyAction::CodeSizeReset),
            }
            .to_string(),
            Control::Stepper(
                settings.code_size().to_string(),
                size_buttons_disabled(settings.code_size()),
            ),
            RowAction::CodeSize,
        ),
        row(
            t(UiText::OwnColors),
            t(UiText::OwnColorsNote),
            Control::Button(t(UiText::OpenFile).into()),
            RowAction::OpenSettings,
        ),
        group(t(UiText::EditorGroup), ""),
        row(
            t(UiText::WrapSetting),
            &Phrase::WrapNote(&key_label(KeyAction::ViewWrap)).to_string(),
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

fn language_state(
    is_enabled: bool,
    is_served: bool,
    server: Option<LanguageServerView>,
) -> &'static str {
    match (is_enabled, server.map(|server| server.state)) {
        (false, _) => t(UiText::LanguageOff),
        _ if !is_served => "",
        (_, Some(ServerState::Preparing)) => t(UiText::PreparingServer),
        (_, Some(ServerState::Absent)) => t(UiText::HighlightOnlyState),
        (_, Some(ServerState::Running)) => t(UiText::ServerRunning),
        (_, Some(ServerState::Waits) | None) => t(UiText::ServerWithFirstFile),
    }
}

fn languages(
    settings: &Settings,
    language_server: &dyn Fn(usize) -> Option<LanguageServerView>,
    key_label: &dyn Fn(KeyAction) -> String,
) -> Vec<SettingRow<RowAction>> {
    let language_row = |module: usize| {
        let is_enabled = settings.languages[module];
        let is_served = has_server(module, &settings.servers);
        let state = language_state(is_enabled, is_served, language_server(module));
        let name = Language::MODULES[module];

        row(
            name,
            state,
            Control::Tile(is_enabled),
            RowAction::Language(module),
        )
    };
    let (served_modules, other_modules): (Vec<usize>, Vec<usize>) =
        (0..Language::MODULES.len()).partition(|&module| has_server(module, &settings.servers));
    let mut rows = vec![group(t(UiText::WithServer), t(UiText::WithServerNote))];
    rows.extend(served_modules.into_iter().map(language_row));
    rows.push(group(t(UiText::HighlightOnly), ""));
    rows.extend(other_modules.into_iter().map(language_row));
    let description = Phrase::ServerGives {
        definition: &key_label(KeyAction::CodeDefinition),
        implementation: &key_label(KeyAction::CodeImplementation),
        usages: &key_label(KeyAction::CodeUsages),
    };
    rows.push(note(&description.to_string()));
    rows.push(note(t(UiText::ServerInstalled)));

    rows
}

/// Карточка GitLab: вход по SSH, адрес и токен. Без токена всё работает, но запросы на слияние
/// видны без названий.
fn gitlab_card(settings: &Settings, inputs: &RowInputs) -> Vec<SettingRow<RowAction>> {
    let host = &settings.gitlab;
    let shown_host = match inputs.typed_gitlab {
        Some(typed_host) => typed_host.to_owned(),
        None if host.is_empty() => t(UiText::NotSet).to_owned(),
        None => host.clone(),
    };
    let title = match host.is_empty() {
        true => t(UiText::GitlabGroup).to_owned(),
        false => format!("{} · {host}", t(UiText::GitlabGroup)),
    };
    let address = row(
        t(UiText::GitlabHost),
        "",
        Control::Value(shown_host),
        RowAction::Gitlab,
    );
    let mut rows = vec![group(&title, t(UiText::GitlabNote)), address];
    if host.is_empty() {
        return rows;
    }
    let name = host.split(':').next().unwrap_or(host);
    let ssh = inputs.gitlab.map(|status| &status.ssh);
    let label = match ssh {
        None => t(UiText::CheckingSsh).to_owned(),
        Some(Ok(user)) => Phrase::SshWorks(user).to_string(),
        Some(Err(_)) => t(UiText::SshRefused).to_owned(),
    };
    rows.push(row(
        &label,
        &format!("ssh -T git@{name}"),
        Control::Button(t(UiText::CheckAgain).into()),
        RowAction::CheckGitlab,
    ));
    if let Some(Err(error)) = ssh {
        rows.push(note(error));
    }
    let token = inputs.gitlab.map(|status| &status.token);
    let mask = match token {
        Some(TokenStatus::Valid { mask, .. } | TokenStatus::Refused { mask }) => mask.clone(),
        Some(TokenStatus::Missing) | None => t(UiText::NotSet).to_owned(),
    };
    rows.push(row(
        t(UiText::AccessToken),
        t(UiText::TokenOptional),
        Control::Value(mask),
        RowAction::GitlabToken,
    ));
    rows.push(match token {
        Some(TokenStatus::Valid { .. } | TokenStatus::Refused { .. }) => row(
            t(UiText::StoredToken),
            "",
            Control::Button(t(UiText::ForgetToken).into()),
            RowAction::ForgetToken,
        ),
        Some(TokenStatus::Missing) | None => row(
            t(UiText::NewToken),
            t(UiText::TokenRights),
            Control::Button(t(UiText::CreateToken).into()),
            RowAction::CreateToken,
        ),
    });
    rows.extend(token.map(|token| {
        note(&match token {
            TokenStatus::Missing => t(UiText::WithoutToken).to_owned(),
            TokenStatus::Valid { until: None, .. } => t(UiText::TokenWorks).to_owned(),
            TokenStatus::Valid {
                until: Some(until), ..
            } => Phrase::TokenUntil(until).to_string(),
            TokenStatus::Refused { .. } => t(UiText::TokenRefused).to_owned(),
        })
    }));

    rows
}

fn connections(
    settings: &Settings,
    inputs: &RowInputs,
    report: &[String],
) -> Vec<SettingRow<RowAction>> {
    let mut rows = gitlab_card(settings, inputs);
    rows.extend([
        note(t(UiText::TokensNote)),
        group(t(UiText::OtherConnections), ""),
        row(
            t(UiText::SectionConnections),
            t(UiText::ConnectionsNote),
            Control::Button(t(UiText::Check).into()),
            RowAction::Connectors,
        ),
    ]);
    if !report.is_empty() {
        rows.push(group(t(UiText::Report), ""));
        rows.extend(report.iter().map(|line| note(line)));
    }

    rows
}

/// Путь к скрипту проверки в её команде - первое слово с расширением скрипта.
pub(super) fn script(command: &str) -> Option<String> {
    let scripts = [".php", ".sh", ".py", ".rb", ".js", ".pl"];

    command
        .split_whitespace()
        .find(|word| scripts.iter().any(|extension| word.ends_with(extension)))
        .map(str::to_owned)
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
            &Phrase::CheckCode(&check.name).to_string(),
            &code,
            Control::Button(t(UiText::OpenButton).into()),
            RowAction::CheckCode(number),
        ));
    }
    rows.push(row(
        t(UiText::NewCheck),
        t(UiText::NewCheckNote),
        Control::Button(t(UiText::Add).into()),
        RowAction::AddCheck,
    ));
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
    /// Открыть поле узла GitLab с нынешним значением.
    EditGitlab(String),
    /// Открыть пустое поле токена.
    EditToken,
    ForgetToken,
    CheckGitlab,
    CreateToken,
    Connectors,
    /// Открыть скрипт проверки по этому пути; `None` - в команде нет скрипта.
    CheckCode(Option<String>),
    AddCheck,
    /// Нажать кнопку строки обновления.
    Update,
    Changelog,
    SourceCode,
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
    let toggled = |is_on: bool| if is_on { "off" } else { "on" }.to_owned();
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
                RowAction::FontSize => (
                    "font_size",
                    (settings.zoom * pepe_ui::draw::FONT_SIZE).round(),
                ),
                _ => ("code_size", settings.code_size()),
            };
            let size = current_size + step as f32;
            let size = size.clamp(*settings::FONT_SIZES.start(), *settings::FONT_SIZES.end());

            (key.into(), size.to_string())
        }
        RowAction::CheckUpdates => ("check_updates".into(), toggled(settings.check_updates)),
        RowAction::Wrap => ("wrap".into(), toggled(settings.wrap)),
        RowAction::Inlays => ("inlay_hints".into(), toggled(settings.inlays)),
        RowAction::Invisibles => ("invisible_characters".into(), toggled(settings.invisibles)),
        RowAction::ChangedFolders => ("changed_folders".into(), toggled(settings.changed_folders)),
        RowAction::Language(module) => (
            format!("language.{}", Language::MODULES[module]),
            toggled(settings.languages[module]),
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
                toggled(check.enabled),
            )
        }
        RowAction::OpenSettings => return RowEffect::OpenSettings,
        RowAction::Gitlab => return RowEffect::EditGitlab(settings.gitlab.clone()),
        RowAction::GitlabToken => return RowEffect::EditToken,
        RowAction::ForgetToken => return RowEffect::ForgetToken,
        RowAction::CheckGitlab => return RowEffect::CheckGitlab,
        RowAction::CreateToken => return RowEffect::CreateToken,
        RowAction::Connectors => return RowEffect::Connectors,
        RowAction::CheckCode(number) => {
            return RowEffect::CheckCode(script(&settings.checks[number].command));
        }
        RowAction::AddCheck => return RowEffect::AddCheck,
        RowAction::Update => return RowEffect::Update,
        RowAction::Changelog => return RowEffect::Changelog,
        RowAction::SourceCode => return RowEffect::SourceCode,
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
        let toggled = if settings.wrap { "off" } else { "on" };
        assert_eq!(
            row_effect(RowAction::Wrap, 1, None, &settings),
            RowEffect::Store("wrap".into(), toggled.into())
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
                let rows = rows(VIEW, &settings, (None, &[]), &EMPTY_INPUTS);
                let row = rows.iter().find(|row| row.action == RowAction::UiLanguage);
                let Control::Segments(names, chosen) = &row.unwrap().control else {
                    panic!("не переключатель");
                };
                assert_eq!(
                    names[..],
                    [t(UiText::LanguageOfSystem), "Русский", "English"]
                );
                assert_eq!(*chosen, index);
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
    }
}
