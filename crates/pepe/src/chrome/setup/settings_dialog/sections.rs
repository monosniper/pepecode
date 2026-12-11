//! Строки разделов экрана настроек с нынешними значениями.

use pepe_ui::keys::Act;

use super::{
    CHECKS, CONNECTIONS, ENVIRONMENT, LANGUAGES, RowAction, THEMES, VIEW, at_ends, rows::script,
};
use crate::{
    config::settings::Settings,
    lang::syntax::{Class, Language},
    lsp::language_servers::Servers,
    paint::{self, Control, Field, Painter},
    text::{Phrase, Text, t},
    theme::{self, Theme},
};

/// Чужое, что показывают строки: подписи клавиш, состояние серверов, набранный адрес GitLab,
/// итог проверки окружения.
pub(crate) struct Around<'a> {
    pub(crate) keys: &'a Painter,
    pub(crate) lsp: &'a Servers,
    pub(crate) typed_gitlab: Option<&'a str>,
    pub(crate) needs: Option<&'a [crate::platform::environment::Requirement]>,
}

impl crate::chrome::setup::Setup {
    /// Строки раздела `section` с нынешними значениями.
    pub(crate) fn setup_rows(
        &self,
        section: usize,
        now: &Settings,
        around: &Around,
    ) -> Vec<Field<RowAction>> {
        match section {
            VIEW => view(now, self.dialog.style_cards.as_ref(), around.keys),
            LANGUAGES => languages(now, around.lsp, around.keys),
            CONNECTIONS => connections(now, around.typed_gitlab, &self.dialog.report),
            CHECKS => checks(now),
            ENVIRONMENT => super::environment::environment_rows(around.needs),
            _ => Vec::new(),
        }
    }
}

fn row(label: &str, caption: &str, control: Control, act: RowAction) -> Field<RowAction> {
    Field {
        label: label.to_owned(),
        caption: caption.to_owned(),
        control,
        act,
    }
}

fn group(label: &str, caption: &str) -> Field<RowAction> {
    row(label, caption, Control::Group, RowAction::Nothing)
}

fn note(text: &str) -> Field<RowAction> {
    row(text, "", Control::Note, RowAction::Nothing)
}

fn view(
    now: &Settings,
    style_cards: Option<&(String, Vec<paint::Card>)>,
    keys: &Painter,
) -> Vec<Field<RowAction>> {
    let cards = theme_cards();
    let chosen = theme::NAMES.iter().position(|name| *name == now.theme_name);
    let size = (now.zoom * paint::FONT_SIZE).round();
    let palettes = style_cards
        .filter(|(theme, _)| *theme == now.theme_name)
        .map_or_else(Vec::new, |(_, cards)| cards.clone());
    let style = (theme::STYLES.iter()).position(|(name, _)| *name == now.syntax_name);
    vec![
        group(t(Text::Theme), ""),
        row(
            "",
            "",
            Control::Cards(cards, chosen.unwrap_or(0)),
            RowAction::Theme,
        ),
        group(t(Text::HighlightStyle), t(Text::OverAnyTheme)),
        row(
            "",
            "",
            Control::Cards(palettes, style.unwrap_or(0)),
            RowAction::Style,
        ),
        group(t(Text::Font), ""),
        row(
            t(Text::FontSize),
            t(Text::FontSizeNote),
            Control::Stepper(size.to_string(), at_ends(size)),
            RowAction::FontSize,
        ),
        row(
            t(Text::CodeSize),
            &Phrase::CodeSizeNote {
                wheel: &crate::keymap::pressed::Gesture::CodeSize.mods(),
                reset: &keys.key(Act::CodeSizeReset),
            }
            .to_string(),
            Control::Stepper(now.code_size().to_string(), at_ends(now.code_size())),
            RowAction::CodeSize,
        ),
        row(
            t(Text::OwnColors),
            t(Text::OwnColorsNote),
            Control::Button(t(Text::OpenFile).into()),
            RowAction::OpenSettings,
        ),
        group(t(Text::EditorGroup), ""),
        row(
            t(Text::WrapLines),
            &Phrase::WrapNote(&keys.key(Act::ViewWrap)).to_string(),
            Control::Toggle(now.wrap),
            RowAction::Wrap,
        ),
        row(
            t(Text::InlayHints),
            t(Text::InlayHintsNote),
            Control::Toggle(now.inlays),
            RowAction::Inlays,
        ),
        row(
            t(Text::ChangedFolders),
            t(Text::ChangedFoldersNote),
            Control::Toggle(now.changed_folders),
            RowAction::ChangedFolders,
        ),
    ]
}

/// Карточки тем: имя, пояснение и образец кода в цветах темы.
fn theme_cards() -> Vec<paint::Card> {
    theme::NAMES
        .iter()
        .zip(THEMES)
        .filter_map(|(name, (title, kind))| {
            let theme = Theme::named(name)?;
            let color = |class: Class| theme.syntax[class.index()];

            Some(paint::Card {
                name: title.to_owned(),
                note: kind.to_owned(),
                background: theme.background,
                chrome: theme.chrome,
                text: theme.text,
                sample: vec![
                    vec![
                        ("public", color(Class::Keyword)),
                        ("function", color(Class::Keyword)),
                        ("logout", color(Class::Function)),
                    ],
                    vec![
                        ("$ttl", theme.text),
                        ("=", theme.dim),
                        ("config", color(Class::Function)),
                    ],
                    vec![
                        ("// TTL", color(Class::Comment)),
                        (t(Text::SampleFrom), color(Class::Comment)),
                    ],
                    vec![
                        ("return", color(Class::Keyword)),
                        ("'ok'", color(Class::String)),
                    ],
                ],
                code: false,
            })
        })
        .collect()
}

fn languages(now: &Settings, lsp: &Servers, keys: &Painter) -> Vec<Field<RowAction>> {
    let switch = |module: usize| {
        let on = now.languages[module];
        let served = crate::lsp::registry::has_server(module, &now.servers);
        let state = lsp.language_state(module, on, served);
        let name = Language::MODULES[module];

        row(name, state, Control::Tile(on), RowAction::Language(module))
    };
    let (served, plain): (Vec<usize>, Vec<usize>) = (0..Language::MODULES.len())
        .partition(|&module| crate::lsp::registry::has_server(module, &now.servers));
    let mut rows = vec![group(t(Text::WithServer), t(Text::WithServerNote))];
    rows.extend(served.into_iter().map(switch));
    rows.push(group(t(Text::HighlightOnly), ""));
    rows.extend(plain.into_iter().map(switch));
    let gives = Phrase::ServerGives {
        definition: &keys.key(Act::CodeDefinition),
        implementation: &keys.key(Act::CodeImplementation),
        usages: &keys.key(Act::CodeUsages),
    };
    rows.push(note(&gives.to_string()));
    rows.push(note(t(Text::ServerInstalled)));

    rows
}

fn connections(now: &Settings, typed: Option<&str>, report: &[String]) -> Vec<Field<RowAction>> {
    // Пока значение правится, в поле - набранное.
    let host = match typed {
        Some(typed) => typed.to_owned(),
        None if now.gitlab.is_empty() => t(Text::NotSet).to_owned(),
        None => now.gitlab.clone(),
    };
    let mut rows = vec![
        group("GitLab", ""),
        row(
            t(Text::GitlabHost),
            t(Text::GitlabHostNote),
            Control::Value(host),
            RowAction::Gitlab,
        ),
        row(
            t(Text::SectionConnections),
            t(Text::ConnectionsNote),
            Control::Button(t(Text::Check).into()),
            RowAction::Connectors,
        ),
    ];
    if !report.is_empty() {
        rows.push(group(t(Text::Report), ""));
        rows.extend(report.iter().map(|line| note(line)));
    }

    rows
}

fn checks(now: &Settings) -> Vec<Field<RowAction>> {
    let segments = vec![
        t(Text::ChangedLines).to_owned(),
        t(Text::WholeProject).to_owned(),
    ];
    let mut rows = vec![
        group(t(Text::WhenAndWhat), ""),
        row(
            t(Text::WhatToCheck),
            t(Text::WhatToCheckNote),
            Control::Segments(segments, usize::from(now.whole_project)),
            RowAction::Scope,
        ),
        group(t(Text::SectionChecks), t(Text::ChecksNote)),
    ];
    for (number, check) in now.checks.iter().enumerate() {
        let files = match check.extensions.is_empty() {
            true => t(Text::AnyFiles).to_owned(),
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
            Control::Button(t(Text::OpenButton).into()),
            RowAction::CheckCode(number),
        ));
    }
    rows.push(row(
        t(Text::NewCheck),
        t(Text::NewCheckNote),
        Control::Button(t(Text::Add).into()),
        RowAction::AddCheck,
    ));
    rows.push(note(t(Text::ChecksMarks)));
    rows.push(note(t(Text::ChecksInSettings)));

    rows
}
