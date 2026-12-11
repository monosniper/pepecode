//! Маршрутизация к строкам экрана настроек и к получателям новых настроек.

use crate::{
    app::App,
    chrome::settings_dialog::{RowAction, sections::Around},
    config::settings::Settings,
    paint::Field,
    search::prompt::PromptKind,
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

        (self.parts.chrome).setup_rows(section, self.parts.config.settings(), &around)
    }
}

impl App {
    /// Настройки сменились с `before` на `after`: проверки, экран настроек, масштаб, языки и
    /// серверы следуют за ними.
    pub(crate) fn apply_settings(&mut self, before: &Settings, after: &Settings) {
        // Проверки или их область сменились: замечания собираются заново.
        if (&before.checks, before.whole_project) != (&after.checks, after.whole_project) {
            self.parts.lang.forget_checked();
            self.remerge_all();
            self.check_scope();
        }
        if self.parts.chrome.setup().shown.is_some() {
            self.parts.chrome.card_styles(after);
        }
        self.split.zoom = after.zoom;
        // Модуль со сменённой командой сервера готовит её заново.
        let forgotten = before.servers != after.servers;
        self.parts
            .lsp
            .commands_changed(&before.servers, &after.servers);
        let retired = self.stop_unneeded(&after.languages);
        let languages = before.languages != after.languages;
        if languages {
            // Выключенный язык теряет цвета, включённый разбирается и получает свой сервер.
            (0..self.parts.panes.len()).for_each(|index| self.text_changed(index));
        }
        if before.inlays != after.inlays {
            self.inlays_switched();
        }
        if forgotten || retired || languages {
            self.start_servers_for_open_tabs();
        }
    }
}
