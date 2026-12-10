//! Строки разделов настроек с нынешними значениями: темы и стили карточками, языки и их
//! серверы, подключения.

use super::{CHECKS, CONNECTIONS, ENVIRONMENT, LANGUAGES, RowAction, THEMES, VIEW, at_ends};
use crate::text::{Phrase, Text, t};
use crate::{app::App, search::prompt::PromptKind};
use crate::{
    lang::syntax::Language,
    paint::{self, Control, Field},
    theme::{self, Theme},
};
use pepe_ui::keys::Act;

impl App {
    /// Строки раздела `section` с нынешними значениями.
    pub(crate) fn setup_rows(&self, section: usize) -> Vec<Field<RowAction>> {
        let now = &self.chrome.settings;
        let row = |label: &str, caption: &str, control, act| Field {
            label: label.to_owned(),
            caption: caption.to_owned(),
            control,
            act,
        };
        let group =
            |label: &str, caption: &str| row(label, caption, Control::Group, RowAction::Nothing);
        let note = |text: &str| row(text, "", Control::Note, RowAction::Nothing);
        match section {
            VIEW => {
                let cards = theme::NAMES
                    .iter()
                    .zip(THEMES)
                    .filter_map(|(name, (title, kind))| {
                        let theme = Theme::named(name)?;
                        let color = |class: crate::lang::syntax::Class| theme.syntax[class.index()];
                        use crate::lang::syntax::Class;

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
                    });
                let chosen = theme::NAMES.iter().position(|name| *name == now.theme_name);
                let size = (now.zoom * paint::FONT_SIZE).round();
                let palettes = (self.chrome.setup.style_cards.as_ref())
                    .filter(|(theme, _)| *theme == now.theme_name)
                    .map_or_else(Vec::new, |(_, cards)| cards.clone());
                let style = (theme::STYLES.iter()).position(|(name, _)| *name == now.syntax_name);
                vec![
                    group(t(Text::Theme), ""),
                    row(
                        "",
                        "",
                        Control::Cards(cards.collect(), chosen.unwrap_or(0)),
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
                            reset: &self.painter.key(Act::CodeSizeReset),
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
                        &Phrase::WrapNote(&self.painter.key(Act::ViewWrap)).to_string(),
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
            LANGUAGES => {
                let switch = |module: usize| {
                    let on = now.languages[module];
                    let served = crate::lsp::registry::has_server(module, &now.servers);
                    let state = self.lsp.language_state(module, on, served);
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
                    definition: &self.painter.key(Act::CodeDefinition),
                    implementation: &self.painter.key(Act::CodeImplementation),
                    usages: &self.painter.key(Act::CodeUsages),
                };
                rows.push(note(&gives.to_string()));
                rows.push(note(t(Text::ServerInstalled)));

                rows
            }
            CONNECTIONS => {
                // Пока значение правится, в поле - набранное.
                let editing = self
                    .find
                    .prompt()
                    .filter(|prompt| prompt.ask == PromptKind::Gitlab);
                let host = match editing {
                    Some(prompt) => prompt.field.text.clone(),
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
                if !self.chrome.setup.report.is_empty() {
                    rows.push(group(t(Text::Report), ""));
                    rows.extend(self.chrome.setup.report.iter().map(|line| note(line)));
                }

                rows
            }
            CHECKS => {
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
            ENVIRONMENT => self.chrome.environment_rows(),
            _ => Vec::new(),
        }
    }
}

/// Путь к файлу кода проверки в её команде: первое слово с расширением скрипта.
pub(super) fn script(command: &str) -> Option<String> {
    let scripts = [".php", ".sh", ".py", ".rb", ".js", ".pl"];

    command
        .split_whitespace()
        .find(|word| scripts.iter().any(|extension| word.ends_with(extension)))
        .map(str::to_owned)
}

/// Карточки стилей подсветки поверх темы `base`: фон темы и образец кода цветами стиля.
fn style_cards(base: Theme) -> Vec<paint::Card> {
    let cards = theme::STYLES.iter().map(|(name, style)| {
        let styled = base.styled(style);
        let color = |scope| {
            crate::lang::syntax::Class::of(scope)
                .map_or(styled.text, |class| styled.syntax[class.index()])
        };
        let (keyword, function, punct, variable, comment, string) = (
            color("keyword"),
            color("function"),
            color("punctuation"),
            color("variable"),
            color("comment"),
            color("string"),
        );
        let sample = vec![
            vec![
                ("public ", keyword),
                ("function ", keyword),
                ("logout", function),
                ("(", punct),
                ("$s", variable),
                (")", punct),
            ],
            vec![("{", punct)],
            vec![(t(Text::SampleComment), comment)],
            vec![
                ("    $ttl", variable),
                (" = ", punct),
                ("config", function),
                ("(", punct),
                ("'session'", string),
                (");", punct),
            ],
            vec![("}", punct)],
        ];
        let note = match *name {
            "theme" => "PepeCode",
            "idea" => "IDEA",
            _ => "Helix",
        };

        paint::Card {
            name: theme::label(style).to_owned(),
            note: note.to_owned(),
            background: base.background,
            chrome: base.chrome,
            text: base.text,
            sample,
            code: true,
        }
    });

    cards.collect()
}

impl crate::chrome::Chrome {
    /// Стили подсветки для экрана настроек: карточка - фон темы и образец кода цветами стиля.
    /// Собираются на смену темы, а не на каждый кадр экрана.
    pub(super) fn card_styles(&mut self) {
        let now = &self.settings;
        if (self.setup.style_cards.as_ref()).is_none_or(|(theme, _)| *theme != now.theme_name) {
            let cards = style_cards(Theme::named(&now.theme_name).unwrap_or(now.theme));
            self.setup.style_cards = Some((now.theme_name.clone(), cards));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
