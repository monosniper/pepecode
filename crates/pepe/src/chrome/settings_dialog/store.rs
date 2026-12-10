//! Запись выбора в файл настроек в фоне и применение прочитанных настроек.

use std::{fs, io, path::Path};

use crate::chrome::settings;
use crate::text::Phrase;

/// Пишет значения `values` в файл настроек `path`; возвращает новый текст файла.
pub(crate) fn write_settings(path: &Path, values: &[(String, String)]) -> Result<String, String> {
    let read = crate::infra::util::read_regular(path, crate::infra::util::STATE);
    let text = match read.and_then(|bytes| String::from_utf8(bytes).map_err(io::Error::other)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(settings::TEMPLATE.to_owned()),
        read => read,
    };
    let written = text.and_then(|text| {
        let text = values
            .iter()
            .fold(text, |text, (key, value)| settings::set(&text, key, value));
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
        let values = [("theme".to_owned(), "forest".to_owned())];
        let written = write_settings(&path, &values).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), written);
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
