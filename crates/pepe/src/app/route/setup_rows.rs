//! Маршрутизация к строкам экрана настроек и записи настроек.

use crate::{
    app::{App, ChromeEvent, Event},
    chrome::{
        settings,
        settings_dialog::{
            CHECKS, CONNECTIONS, ENVIRONMENT, LANGUAGES, RowAction, THEMES, VIEW, at_ends,
            rows::script, store::write_settings,
        },
        status::BackgroundWork,
    },
    lang::syntax::Language,
    paint,
    paint::{Control, Field},
    search::prompt::PromptKind,
    text::{Phrase, Text, t},
    theme,
    theme::Theme,
};
use pepe_ui::keys::Act;

impl App {
    /// Строки раздела `section` с нынешними значениями.
    pub(crate) fn setup_rows(&self, section: usize) -> Vec<Field<RowAction>> {
        let now = self.chrome.settings();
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
                let palettes = (self.chrome.setup().style_cards.as_ref())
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
                if !self.chrome.setup().report.is_empty() {
                    rows.push(group(t(Text::Report), ""));
                    rows.extend(self.chrome.setup().report.iter().map(|line| note(line)));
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

impl App {
    /// Записывает значение в файл настроек в фоновом потоке; новый текст файла приходит
    /// событием `SettingsWritten`.
    pub(crate) fn store(&mut self, key: String, value: String) {
        self.store_all(vec![(key, Some(value))]);
    }

    /// Запись вкладок кончилась: ждавшие её значения настроек пишутся.
    pub(crate) fn store_pending(&mut self) {
        if !self.chrome.setup().pending.is_empty() {
            let pending = std::mem::take(&mut self.chrome.setup_mut().pending);
            self.store_all(pending);
        }
    }

    /// Записывает несколько значений в файл настроек одной записью; `None` удаляет строки
    /// ключа.
    pub(crate) fn store_all(&mut self, values: Vec<(String, Option<String>)>) {
        // Прошлая запись настроек или запись вкладок ещё идёт: новая прочла бы файл без неё
        // или затёрла бы записанное вкладкой. Значения ждут её конца.
        if self.busy.has(BackgroundWork::SavingSettings) || self.busy.has(BackgroundWork::Saving) {
            return self.chrome.setup_mut().pending.extend(values);
        }
        let Some(path) = settings::path() else {
            return self.fail(t(Text::NoSettingsDir).into());
        };
        let proxy = self.proxy.clone();
        self.begin(BackgroundWork::SavingSettings);
        self.chrome.setup_mut().settings_writer = Some(crate::infra::guard::spawn(
            "запись настроек",
            move || {
                let written = write_settings(&path, &values);
                // Ошибка отправки означает, что цикл событий уже завершён.
                let _ = proxy.send_event(Event::Chrome(ChromeEvent::SettingsWritten(written)));
            },
        ));
    }

    /// Файл настроек записан: его текст применяется, открытая вкладка файла перечитывается.
    pub(crate) fn settings_written(&mut self, written: Result<String, String>) {
        let pending = std::mem::take(&mut self.chrome.setup_mut().pending);
        if !pending.is_empty() {
            self.store_all(pending);
        }
        match written {
            Ok(text) => {
                let (settings, problems) = settings::parse(&text);
                self.apply_settings(settings, problems);
                self.chrome.setup_mut().applied = text;
                let tab = settings::path().and_then(|path| self.tabs.index_of(&path));
                if let Some(index) = tab {
                    self.recheck(index);
                }
            }
            Err(error) => self.fail(error),
        }
    }

    /// Применяет настройки; первая из строк `problems` о том, что в них не разобрано,
    /// показывается в строке статуса.
    pub(crate) fn apply_settings(&mut self, settings: settings::Settings, problems: Vec<String>) {
        let checks = (
            self.chrome.settings().checks.clone(),
            self.chrome.settings().whole_project,
        );
        let inlays = self.chrome.settings().inlays;
        let servers = std::mem::replace(self.chrome.settings_mut(), settings.clone()).servers;
        let languages = self.chrome.settings().languages;
        // Проверки или их область сменились: замечания собираются заново.
        if checks != (settings.checks.clone(), settings.whole_project) {
            self.lang.forget_checked();
            self.remerge_all();
            self.check_scope();
        }
        self.painter.set_theme(settings.theme);
        self.painter.set_keys(settings.keymap.labels());
        if self.chrome.setup().shown.is_some() {
            self.chrome.card_styles();
        }
        self.split.zoom = settings.zoom;
        self.painter
            .set_code_zoom(self.chrome.settings().code_zoom());
        // Модуль со сменённой командой сервера готовит её заново.
        let forgotten = servers != settings.servers;
        self.lsp.commands_changed(&servers, &settings.servers);
        let retired = self.stop_unneeded(&settings.languages);
        if languages != settings.languages {
            // Выключенный язык теряет цвета, включённый разбирается и получает свой сервер.
            (0..self.tabs.len()).for_each(|index| self.text_changed(index));
        }
        if inlays != settings.inlays {
            self.inlays_switched();
        }
        if forgotten || retired || languages != settings.languages {
            self.start_servers_for_open_tabs();
        }
        for problem in problems.iter().skip(1) {
            log!("{problem}");
        }
        match problems.into_iter().next() {
            Some(problem) => self.show_notice(problem),
            None => self.redraw(),
        }
    }
}
