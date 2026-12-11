//! Маршрутизация к строкам экрана настроек и к получателям новых настроек.

use crate::{
    app::App,
    chrome::setup::settings_dialog::{RowAction, sections::Around},
    config::settings::Settings,
    paint::Field,
    search::prompt::msg::PromptKind,
};

impl App {
    /// Строки раздела `section` экрана настроек.
    pub(crate) fn setup_rows(&self, section: usize) -> Vec<Field<RowAction>> {
        let typed = (self.parts.prompt.line()).filter(|prompt| prompt.ask == PromptKind::Gitlab);
        let around = Around {
            keys: &self.painter,
            lsp: &self.parts.lsp,
            typed_gitlab: typed.map(|prompt| prompt.field.text.as_str()),
            needs: self.parts.need.surveyed(),
        };

        self.parts
            .setup
            .setup_rows(section, self.parts.config.settings(), &around)
    }
}

impl App {
    /// Настройки сменились на `after`: экран настроек следует за ними.
    pub(crate) fn apply_settings(&mut self, _before: &Settings, after: &Settings) {
        if self.parts.setup.dialog().shown.is_some() {
            self.parts.setup.card_styles(after);
        }
    }
}
