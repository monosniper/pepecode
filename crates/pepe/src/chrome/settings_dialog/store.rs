//! Запись выбора в файл настроек в фоне и применение прочитанных настроек.

use crate::app::ChromeEvent;
use std::{fs, io, path::Path};

use crate::chrome::settings;
use crate::text::{Phrase, Text, t};
use crate::{
    app::{App, Event},
    chrome::status::BackgroundWork,
};

impl App {
    /// Записывает значение в файл настроек в фоновом потоке; новый текст файла приходит
    /// событием `SettingsWritten`.
    pub(super) fn store(&mut self, key: String, value: String) {
        self.store_all(vec![(key, Some(value))]);
    }

    /// Запись вкладок кончилась: ждавшие её значения настроек пишутся.
    pub(crate) fn store_pending(&mut self) {
        if !self.chrome.setup.pending.is_empty() {
            let pending = std::mem::take(&mut self.chrome.setup.pending);
            self.store_all(pending);
        }
    }

    /// Записывает несколько значений в файл настроек одной записью; `None` удаляет строки
    /// ключа.
    pub(crate) fn store_all(&mut self, values: Vec<(String, Option<String>)>) {
        // Прошлая запись настроек или запись вкладок ещё идёт: новая прочла бы файл без неё
        // или затёрла бы записанное вкладкой. Значения ждут её конца.
        if self.busy.has(BackgroundWork::SavingSettings) || self.busy.has(BackgroundWork::Saving) {
            return self.chrome.setup.pending.extend(values);
        }
        let Some(path) = settings::path() else {
            return self.fail(t(Text::NoSettingsDir).into());
        };
        let proxy = self.proxy.clone();
        self.begin(BackgroundWork::SavingSettings);
        self.chrome.setup.settings_writer = Some(crate::infra::guard::spawn(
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
        let pending = std::mem::take(&mut self.chrome.setup.pending);
        if !pending.is_empty() {
            self.store_all(pending);
        }
        match written {
            Ok(text) => {
                let (settings, problems) = settings::parse(&text);
                self.apply_settings(settings, problems);
                self.chrome.setup.applied = text;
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
            self.chrome.settings.checks.clone(),
            self.chrome.settings.whole_project,
        );
        let inlays = self.chrome.settings.inlays;
        let servers = std::mem::replace(&mut self.chrome.settings, settings.clone()).servers;
        let languages = self.chrome.settings.languages;
        // Проверки или их область сменились: замечания собираются заново.
        if checks != (settings.checks.clone(), settings.whole_project) {
            self.lang.forget_checked();
            self.remerge_all();
            self.check_scope();
        }
        self.painter.set_theme(settings.theme);
        self.painter.set_keys(settings.keymap.labels());
        if self.chrome.setup.shown.is_some() {
            self.chrome.card_styles();
        }
        self.split.zoom = settings.zoom;
        self.painter.set_code_zoom(self.chrome.settings.code_zoom());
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

/// Пишет значения `values` в файл настроек `path` (`None` удаляет строки ключа); возвращает
/// новый текст файла.
pub(super) fn write_settings(
    path: &Path,
    values: &[(String, Option<String>)],
) -> Result<String, String> {
    let read = crate::infra::util::read_regular(path, crate::infra::util::STATE);
    let text = match read.and_then(|bytes| String::from_utf8(bytes).map_err(io::Error::other)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(settings::TEMPLATE.to_owned()),
        read => read,
    };
    let written = text.and_then(|text| {
        let text = values.iter().fold(text, |text, (key, value)| match value {
            Some(value) => settings::set(&text, key, value),
            None => settings::unset(&text, key),
        });
        path.parent().map_or(Ok(()), fs::create_dir_all)?;
        crate::files::save::replace(path, |writer| writer.write_all(text.as_bytes()))?;

        Ok(text)
    });

    written.map_err(|error| Phrase::SettingsNotWritten(&error).to_string())
}

impl crate::chrome::Chrome {
    /// Окно закрывается: идущая запись настроек дописывается, отложенные значения пишутся сразу.
    pub(crate) fn finish_settings_write(&mut self) {
        if let Some(tuner) = self.setup.settings_writer.take() {
            let _ = tuner.join();
        }
        let pending = std::mem::take(&mut self.setup.pending);
        if let (false, Some(path)) = (pending.is_empty(), settings::path())
            && let Err(error) = write_settings(&path, &pending)
        {
            log!("{error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::syntax::Language;

    #[test]
    fn settings_are_written_over_the_template() {
        let dir = crate::infra::util::TempDir::new("tune");
        let path = dir.join("settings.conf");
        let values = [
            ("theme".to_owned(), Some("forest".to_owned())),
            ("key.edit.duplicate".to_owned(), Some("Alt+D".to_owned())),
        ];
        let written = write_settings(&path, &values).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), written);
        let (read, problems) = settings::parse(&written);
        assert_eq!((read.theme_name.as_str(), problems), ("forest", Vec::new()));
        assert!(read.keymap.changed(pepe_ui::keys::Act::EditDuplicate));
        let reset = [("key.edit.duplicate".to_owned(), None)];
        let written = write_settings(&path, &reset).unwrap();
        assert!(!written.contains("key.edit.duplicate ="));
        assert_eq!(settings::parse(&written).0.theme_name, "forest");
    }

    #[test]
    fn changed_server_command_keeps_other_languages() {
        let (mut app, _events) = crate::app::tests::headless();
        let (php, rust) = (Language::Php.module(), Language::Rust.module());
        app.lsp.provide(php, vec!["phpantom".into()]);
        app.lsp.provide(rust, vec!["rust-analyzer".into()]);
        let mut settings = app.chrome.settings.clone();
        settings.servers[rust].command = "ra-custom".into();
        app.apply_settings(settings, Vec::new());
        assert!(app.lsp.server_command(php).is_some());
        assert!(app.lsp.server_command(rust).is_none());
    }

    #[test]
    fn applied_keys_relabel_the_interface() {
        use pepe_ui::keys::Act;

        let (mut app, _events) = crate::app::tests::headless();
        assert_eq!(app.painter.key(Act::FindFile), "Ctrl+Shift+N");
        let (settings, _) = settings::parse("key.find.file = Ctrl+P\nkey.project.open = none\n");
        app.apply_settings(settings, Vec::new());
        assert_eq!(app.painter.key(Act::FindFile), "Ctrl+P");
        assert_eq!(app.painter.key(Act::ProjectOpen), "");
    }

    #[test]
    fn same_settings_text_is_applied_once() {
        let text = "theme = нет-такой\n";
        let (mut app, _events) = crate::app::tests::with_tab("settings.conf", text);
        app.settings_written(Ok(text.into()));
        assert!(app.notice.is_some());
        app.notice = None;
        app.configure(0);
        assert_eq!(app.notice, None);
        app.chrome.setup.applied.clear();
        app.configure(0);
        assert!(app.notice.is_some());
    }
}
