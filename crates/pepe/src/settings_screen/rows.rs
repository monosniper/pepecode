//! Строки разделов экрана настроек с нынешними значениями и что делает выбранная строка: новое
//! значение настройки или действие строки.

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
    text::{Phrase, UiText, t},
    theme,
};

use crate::{
    config::view::Language,
    servers::view::{LanguageServerView, ServerState},
};

/// Разделы по порядку.
pub(super) const SECTIONS: [&str; 6] = [
    t(UiText::SectionView),
    t(UiText::SectionKeys),
    t(UiText::SectionLanguages),
    t(UiText::SectionConnections),
    t(UiText::SectionChecks),
    t(UiText::SectionEnvironment),
];
pub(super) const VIEW: usize = 0;
pub(super) const KEYS: usize = 1;
pub(super) const LANGUAGES: usize = 2;
pub(super) const CONNECTIONS: usize = 3;
pub(super) const CHECKS: usize = 4;
pub(super) const ENVIRONMENT: usize = 5;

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
    ChangedFolders,
    Language(usize),
    Gitlab,
    Connectors,
    Scope,
    /// Включить или выключить проверку с этим номером.
    CheckSwitch(usize),
    /// Открыть код проверки с этим номером.
    CheckCode(usize),
    AddCheck,
    /// Строка раздела "Окружение": её решает `Requirements`.
    Requirement,
    /// Строка только сообщает.
    Nothing,
}

/// Чужое, что показывают строки: подписи клавиш, серверы по модулям, набранный адрес GitLab.
/// Действия строк от него не зависят.
pub(super) struct RowInputs<'a> {
    pub(super) keys: &'a dyn Fn(KeyAction) -> String,
    pub(super) served: &'a dyn Fn(usize) -> Option<LanguageServerView>,
    pub(super) typed_gitlab: Option<&'a str>,
}

/// Без чужого: подписи пустые, о серверах ничего, набранного нет.
pub(super) const EMPTY_INPUTS: RowInputs = RowInputs {
    keys: &|_| String::new(),
    served: &|_| None,
    typed_gitlab: None,
};

/// Строки раздела `section` (кроме "Окружения": его строки - у `Requirements`).
pub(super) fn rows(
    section: usize,
    now: &Settings,
    (cards, report): (Option<&(String, Vec<Card>)>, &[String]),
    around: &RowInputs,
) -> Vec<SettingRow<RowAction>> {
    match section {
        VIEW => view(now, cards, around.keys),
        LANGUAGES => languages(now, around.served, around.keys),
        CONNECTIONS => connections(now, around.typed_gitlab, report),
        CHECKS => checks(now),
        _ => Vec::new(),
    }
}

fn row(label: &str, caption: &str, control: Control, act: RowAction) -> SettingRow<RowAction> {
    SettingRow {
        label: label.to_owned(),
        caption: caption.to_owned(),
        control,
        action: act,
    }
}

fn group(label: &str, caption: &str) -> SettingRow<RowAction> {
    row(label, caption, Control::Group, RowAction::Nothing)
}

fn note(text: &str) -> SettingRow<RowAction> {
    row(text, "", Control::Note, RowAction::Nothing)
}

/// Отключены ли "−" и "+" у размера шрифта `size`: он на пределе `FONT_SIZES`.
fn size_buttons_disabled(size: f32) -> [bool; 2] {
    let sizes = settings::FONT_SIZES;

    [size <= *sizes.start(), size >= *sizes.end()]
}

fn view(
    now: &Settings,
    style_cards: Option<&(String, Vec<Card>)>,
    keys: &dyn Fn(KeyAction) -> String,
) -> Vec<SettingRow<RowAction>> {
    let cards = theme_cards();
    let chosen = theme::NAMES.iter().position(|name| *name == now.theme_name);
    let size = (now.zoom * FONT_SIZE).round();
    let palettes = style_cards
        .filter(|(theme, _)| *theme == now.theme_name)
        .map_or_else(Vec::new, |(_, cards)| cards.clone());
    let style = (theme::STYLES.iter()).position(|(name, _)| *name == now.syntax_name);
    vec![
        group(t(UiText::Theme), ""),
        row(
            "",
            "",
            Control::Cards(cards, chosen.unwrap_or(0)),
            RowAction::Theme,
        ),
        group(t(UiText::HighlightStyle), t(UiText::OverAnyTheme)),
        row(
            "",
            "",
            Control::Cards(palettes, style.unwrap_or(0)),
            RowAction::SyntaxStyle,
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
                reset: &keys(KeyAction::CodeSizeReset),
            }
            .to_string(),
            Control::Stepper(
                now.code_size().to_string(),
                size_buttons_disabled(now.code_size()),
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
            t(UiText::WrapLines),
            &Phrase::WrapNote(&keys(KeyAction::ViewWrap)).to_string(),
            Control::Toggle(now.wrap),
            RowAction::Wrap,
        ),
        row(
            t(UiText::InlayHints),
            t(UiText::InlayHintsNote),
            Control::Toggle(now.inlays),
            RowAction::Inlays,
        ),
        row(
            t(UiText::ChangedFolders),
            t(UiText::ChangedFoldersNote),
            Control::Toggle(now.changed_folders),
            RowAction::ChangedFolders,
        ),
    ]
}

/// Подпись состояния языка: выключен, сервер готовится, только подсветка, запущен, с первым
/// файлом.
fn language_state(on: bool, served: bool, view: Option<LanguageServerView>) -> &'static str {
    match (on, view.map(|view| view.state)) {
        (false, _) => t(UiText::LanguageOff),
        _ if !served => "",
        (_, Some(ServerState::Preparing)) => t(UiText::PreparingServer),
        (_, Some(ServerState::Absent)) => t(UiText::HighlightOnlyState),
        (_, Some(ServerState::Running)) => t(UiText::ServerRunning),
        (_, Some(ServerState::Waits) | None) => t(UiText::ServerWithFirstFile),
    }
}

fn languages(
    now: &Settings,
    served_view: &dyn Fn(usize) -> Option<LanguageServerView>,
    keys: &dyn Fn(KeyAction) -> String,
) -> Vec<SettingRow<RowAction>> {
    let switch = |module: usize| {
        let on = now.languages[module];
        let served = has_server(module, &now.servers);
        let state = language_state(on, served, served_view(module));
        let name = Language::MODULES[module];

        row(name, state, Control::Tile(on), RowAction::Language(module))
    };
    let (served, plain): (Vec<usize>, Vec<usize>) =
        (0..Language::MODULES.len()).partition(|&module| has_server(module, &now.servers));
    let mut rows = vec![group(t(UiText::WithServer), t(UiText::WithServerNote))];
    rows.extend(served.into_iter().map(switch));
    rows.push(group(t(UiText::HighlightOnly), ""));
    rows.extend(plain.into_iter().map(switch));
    let gives = Phrase::ServerGives {
        definition: &keys(KeyAction::CodeDefinition),
        implementation: &keys(KeyAction::CodeImplementation),
        usages: &keys(KeyAction::CodeUsages),
    };
    rows.push(note(&gives.to_string()));
    rows.push(note(t(UiText::ServerInstalled)));

    rows
}

fn connections(
    now: &Settings,
    typed: Option<&str>,
    report: &[String],
) -> Vec<SettingRow<RowAction>> {
    let host = match typed {
        Some(typed) => typed.to_owned(),
        None if now.gitlab.is_empty() => t(UiText::NotSet).to_owned(),
        None => now.gitlab.clone(),
    };
    let mut rows = vec![
        group(t(UiText::GitlabGroup), ""),
        row(
            t(UiText::GitlabHost),
            t(UiText::GitlabHostNote),
            Control::Value(host),
            RowAction::Gitlab,
        ),
        row(
            t(UiText::SectionConnections),
            t(UiText::ConnectionsNote),
            Control::Button(t(UiText::Check).into()),
            RowAction::Connectors,
        ),
    ];
    if !report.is_empty() {
        rows.push(group(t(UiText::Report), ""));
        rows.extend(report.iter().map(|line| note(line)));
    }

    rows
}

/// Путь к файлу кода проверки в её команде: первое слово с расширением скрипта.
pub(super) fn script(command: &str) -> Option<String> {
    let scripts = [".php", ".sh", ".py", ".rb", ".js", ".pl"];

    command
        .split_whitespace()
        .find(|word| scripts.iter().any(|extension| word.ends_with(extension)))
        .map(str::to_owned)
}

fn checks(now: &Settings) -> Vec<SettingRow<RowAction>> {
    let segments = vec![
        t(UiText::ChangedLines).to_owned(),
        t(UiText::WholeProject).to_owned(),
    ];
    let mut rows = vec![
        group(t(UiText::WhenAndWhat), ""),
        row(
            t(UiText::WhatToCheck),
            t(UiText::WhatToCheckNote),
            Control::Segments(segments, usize::from(now.whole_project)),
            RowAction::Scope,
        ),
        group(t(UiText::SectionChecks), t(UiText::ChecksNote)),
    ];
    for (number, check) in now.checks.iter().enumerate() {
        let files = match check.extensions.is_empty() {
            true => t(UiText::AnyFiles).to_owned(),
            false => check
                .extensions
                .iter()
                .map(|ext| format!("*.{ext}"))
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

/// Что делать по строке настроек.
#[derive(Debug, PartialEq)]
pub(super) enum RowEffect {
    /// Записать значение ключа.
    Store(String, String),
    OpenSettings,
    /// Открыть поле узла GitLab с нынешним значением.
    EditGitlab(String),
    Connectors,
    /// Открыть код проверки: путь сценария, `None` - команда без сценария.
    CheckCode(Option<String>),
    AddCheck,
    Nothing,
}

/// Строка с действием `act`: значение на шаг `step` (или карточка `card`) дальше нынешнего
/// `now` либо действие строки.
pub(super) fn row_effect(
    act: RowAction,
    step: isize,
    card: Option<usize>,
    now: &Settings,
) -> RowEffect {
    let switch = |on: bool| if on { "off" } else { "on" }.to_owned();
    let next = |names: &[&str], now: &str| {
        let at = names.iter().position(|name| *name == now).unwrap_or(0);
        let next = (at as isize + step).rem_euclid(names.len() as isize) as usize;

        names[card.unwrap_or(next)].to_owned()
    };
    let (key, value) = match act {
        RowAction::Theme => ("theme".to_owned(), next(&theme::NAMES, &now.theme_name)),
        RowAction::SyntaxStyle => {
            let names: Vec<&str> = theme::STYLES.iter().map(|(name, _)| *name).collect();

            ("syntax".to_owned(), next(&names, &now.syntax_name))
        }
        RowAction::FontSize | RowAction::CodeSize => {
            let (key, now) = match act {
                RowAction::FontSize => ("font_size", (now.zoom * pepe_ui::draw::FONT_SIZE).round()),
                _ => ("code_size", now.code_size()),
            };
            let size = now + step as f32;
            let size = size.clamp(*settings::FONT_SIZES.start(), *settings::FONT_SIZES.end());

            (key.into(), size.to_string())
        }
        RowAction::Wrap => ("wrap".into(), switch(now.wrap)),
        RowAction::Inlays => ("inlay_hints".into(), switch(now.inlays)),
        RowAction::ChangedFolders => ("changed_folders".into(), switch(now.changed_folders)),
        RowAction::Language(module) => (
            format!("language.{}", Language::MODULES[module]),
            switch(now.languages[module]),
        ),
        RowAction::Scope => {
            let whole = card.map_or(!now.whole_project, |segment| segment == 1);
            let scope = if whole { "project" } else { "changed" };

            ("checks.scope".into(), scope.into())
        }
        RowAction::CheckSwitch(number) => {
            let check = &now.checks[number];

            (
                format!("check.{}.enabled", check.name),
                switch(check.enabled),
            )
        }
        RowAction::OpenSettings => return RowEffect::OpenSettings,
        RowAction::Gitlab => return RowEffect::EditGitlab(now.gitlab.clone()),
        RowAction::Connectors => return RowEffect::Connectors,
        RowAction::CheckCode(number) => {
            return RowEffect::CheckCode(script(&now.checks[number].command));
        }
        RowAction::AddCheck => return RowEffect::AddCheck,
        RowAction::Requirement | RowAction::Nothing => return RowEffect::Nothing,
    };

    RowEffect::Store(key, value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_flip_and_themes_step_round() {
        let now = Settings::default();
        let on = if now.wrap { "off" } else { "on" };
        assert_eq!(
            row_effect(RowAction::Wrap, 1, None, &now),
            RowEffect::Store("wrap".into(), on.into())
        );
        let last = theme::NAMES.len() - 1;
        assert_eq!(
            row_effect(RowAction::Theme, 1, Some(last), &now),
            RowEffect::Store("theme".into(), theme::NAMES[last].into())
        );
        assert_eq!(
            row_effect(RowAction::Nothing, 1, None, &now),
            RowEffect::Nothing
        );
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
