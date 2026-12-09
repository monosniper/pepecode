//! Строки разделов настроек с нынешними значениями: темы и стили карточками, языки и их
//! серверы, подключения.

use super::{Act, CHECKS, CONNECTIONS, LANGUAGES, THEMES, VIEW, at_ends};
use crate::text::{Phrase, Text, t};
use crate::{app::App, search::prompt::Ask};
use crate::{
    lang::syntax::Language,
    paint::{self, Control, Field},
    theme::{self, Theme},
};

impl App {
    /// Стили подсветки для экрана настроек: карточка - фон темы и образец кода цветами стиля.
    /// Собираются на смену темы, а не на каждый кадр экрана.
    pub(super) fn card_styles(&mut self) {
        let now = &self.chrome.settings;
        if (self.chrome.setup.style_cards.as_ref())
            .is_none_or(|(theme, _)| *theme != now.theme_name)
        {
            let cards = style_cards(Theme::named(&now.theme_name).unwrap_or(now.theme));
            self.chrome.setup.style_cards = Some((now.theme_name.clone(), cards));
        }
    }

    /// Строки раздела `section` с нынешними значениями.
    pub(crate) fn setup_rows(&self, section: usize) -> Vec<Field<Act>> {
        let now = &self.chrome.settings;
        let row = |label: &str, caption: &str, control, act| Field {
            label: label.to_owned(),
            caption: caption.to_owned(),
            control,
            act,
        };
        let group = |label: &str, caption: &str| row(label, caption, Control::Group, Act::Nothing);
        let note = |text: &str| row(text, "", Control::Note, Act::Nothing);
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
                        Act::Theme,
                    ),
                    group(t(Text::HighlightStyle), t(Text::OverAnyTheme)),
                    row(
                        "",
                        "",
                        Control::Cards(palettes, style.unwrap_or(0)),
                        Act::Style,
                    ),
                    group(t(Text::Font), ""),
                    row(
                        t(Text::FontSize),
                        t(Text::FontSizeNote),
                        Control::Stepper(size.to_string(), at_ends(size)),
                        Act::FontSize,
                    ),
                    row(
                        t(Text::CodeSize),
                        t(Text::CodeSizeNote),
                        Control::Stepper(now.code_size().to_string(), at_ends(now.code_size())),
                        Act::CodeSize,
                    ),
                    row(
                        t(Text::OwnColors),
                        t(Text::OwnColorsNote),
                        Control::Button(t(Text::OpenFile).into()),
                        Act::OpenSettings,
                    ),
                ]
            }
            LANGUAGES => {
                let switch = |module: usize| {
                    let on = now.languages[module];
                    let state = language_state(&self.lsp, module, on);
                    let name = Language::MODULES[module];

                    row(name, state, Control::Tile(on), Act::Language(module))
                };
                let (served, plain): (Vec<usize>, Vec<usize>) = (0..Language::MODULES.len())
                    .partition(|&module| crate::lsp::has_server(module));
                let mut rows = vec![group(t(Text::WithServer), t(Text::WithServerNote))];
                rows.extend(served.into_iter().map(switch));
                rows.push(group(t(Text::HighlightOnly), ""));
                rows.extend(plain.into_iter().map(switch));
                rows.push(note(t(Text::ServerGives)));
                rows.push(note(t(Text::ServerInstalled)));

                rows
            }
            CONNECTIONS => {
                // Пока значение правится, в поле - набранное.
                let editing =
                    (self.find.prompt.as_ref()).filter(|prompt| prompt.ask == Ask::Gitlab);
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
                        Act::Gitlab,
                    ),
                    row(
                        t(Text::SectionConnections),
                        t(Text::ConnectionsNote),
                        Control::Button(t(Text::Check).into()),
                        Act::Connectors,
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
                        Act::Scope,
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
                        Act::CheckSwitch(number),
                    ));
                    rows.push(row(
                        &Phrase::CheckCode(&check.name).to_string(),
                        &code,
                        Control::Button(t(Text::OpenButton).into()),
                        Act::CheckCode(number),
                    ));
                }
                rows.push(row(
                    t(Text::NewCheck),
                    t(Text::NewCheckNote),
                    Control::Button(t(Text::Add).into()),
                    Act::AddCheck,
                ));
                rows.push(note(t(Text::ChecksMarks)));
                rows.push(note(t(Text::ChecksInSettings)));

                rows
            }
            _ => Vec::new(),
        }
    }
}

/// Подпись строки языка `module` на экране настроек: включён ли он (`on`) и что с его
/// сервером.
pub(super) fn language_state(
    lsp: &crate::lsp::language_servers::Servers,
    module: usize,
    on: bool,
) -> &'static str {
    match (on, lsp.provided.get(&module)) {
        (false, _) => t(Text::LanguageOff),
        _ if !crate::lsp::has_server(module) => "",
        _ if lsp.providing.contains(&module) => t(Text::PreparingServer),
        (_, Some(command)) if command.is_empty() => t(Text::HighlightOnlyState),
        (_, Some(command)) if lsp.services.contains_key(command) => t(Text::ServerRunning),
        _ => t(Text::ServerWithFirstFile),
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

    #[test]
    fn language_row_tells_what_its_server_is_doing() {
        let php = Language::Php.module();
        let mut lsp = crate::lsp::language_servers::Servers::default();
        assert_eq!(language_state(&lsp, php, false), "выключен");
        assert_eq!(language_state(&lsp, php, true), "сервер - с первым файлом");
        lsp.providing.insert(php);
        assert_eq!(language_state(&lsp, php, true), "готовлю сервер…");
        lsp.providing.clear();
        lsp.provided.insert(php, Vec::new());
        assert_eq!(language_state(&lsp, php, true), "только подсветка");
        let markdown = Language::Markdown.module();
        assert_eq!(language_state(&lsp, markdown, true), "");
    }
}
