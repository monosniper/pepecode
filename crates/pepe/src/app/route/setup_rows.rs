//! Маршрутизация к строкам экрана настроек и записи настроек.

use crate::{
    app::{App, ChromeEvent, Event},
    chrome::{
        settings,
        settings_dialog::{RowAction, sections::Around, store::write_settings},
        status::BackgroundWork,
    },
    paint::Field,
    search::prompt::PromptKind,
    text::{Text, t},
};

impl App {
    /// Строки раздела `section` экрана настроек.
    pub(crate) fn setup_rows(&self, section: usize) -> Vec<Field<RowAction>> {
        let typed = (self.parts.prompt.line()).filter(|prompt| prompt.ask == PromptKind::Gitlab);
        let around = Around {
            keys: &self.painter,
            lsp: &self.parts.lsp,
            typed_gitlab: typed.map(|prompt| prompt.field.text.as_str()),
        };

        self.parts.chrome.setup_rows(section, &around)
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
        let pending = self.parts.chrome.take_pending();
        if !pending.is_empty() {
            self.store_all(pending);
        }
    }

    /// Записывает несколько значений в файл настроек одной записью; `None` удаляет строки
    /// ключа.
    pub(crate) fn store_all(&mut self, values: Vec<(String, Option<String>)>) {
        // Прошлая запись настроек или запись вкладок ещё идёт: новая прочла бы файл без неё
        // или затёрла бы записанное вкладкой. Значения ждут её конца.
        if self.parts.busy.has(BackgroundWork::SavingSettings)
            || self.parts.busy.has(BackgroundWork::Saving)
        {
            return self.parts.chrome.defer(values);
        }
        let Some(path) = settings::path() else {
            return self.fail(t(Text::NoSettingsDir).into());
        };
        let proxy = self.proxy.clone();
        self.begin(BackgroundWork::SavingSettings);
        self.parts
            .chrome
            .writing_settings(crate::infra::guard::spawn(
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
        let pending = self.parts.chrome.take_pending();
        if !pending.is_empty() {
            self.store_all(pending);
        }
        match written {
            Ok(text) => {
                let (settings, problems) = settings::parse(&text);
                self.apply_settings(settings, problems);
                self.parts.chrome.applied(text);
                let tab = settings::path().and_then(|path| self.parts.panes.index_of(&path));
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
            self.parts.chrome.settings().checks.clone(),
            self.parts.chrome.settings().whole_project,
        );
        let inlays = self.parts.chrome.settings().inlays;
        let servers = self.parts.chrome.replace_settings(settings.clone()).servers;
        let languages = self.parts.chrome.settings().languages;
        // Проверки или их область сменились: замечания собираются заново.
        if checks != (settings.checks.clone(), settings.whole_project) {
            self.parts.lang.forget_checked();
            self.remerge_all();
            self.check_scope();
        }
        self.painter.set_theme(settings.theme);
        self.painter.set_keys(settings.keymap.labels());
        if self.parts.chrome.setup().shown.is_some() {
            self.parts.chrome.card_styles();
        }
        self.split.zoom = settings.zoom;
        self.painter
            .set_code_zoom(self.parts.chrome.settings().code_zoom());
        // Модуль со сменённой командой сервера готовит её заново.
        let forgotten = servers != settings.servers;
        self.parts.lsp.commands_changed(&servers, &settings.servers);
        let retired = self.stop_unneeded(&settings.languages);
        if languages != settings.languages {
            // Выключенный язык теряет цвета, включённый разбирается и получает свой сервер.
            (0..self.parts.panes.len()).for_each(|index| self.text_changed(index));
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
