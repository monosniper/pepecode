//! Запись выбора в файл настроек в фоне и применение прочитанных настроек.

use std::{fs, io, path::Path};

use crate::chrome::settings;
use crate::text::Phrase;

/// Пишет значения `values` в файл настроек `path` (`None` удаляет строки ключа); возвращает
/// новый текст файла.
pub(crate) fn write_settings(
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
        crate::files::disk::save::replace(path, |writer| writer.write_all(text.as_bytes()))?;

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
        app.parts.lsp.provide(php, vec!["phpantom".into()]);
        app.parts.lsp.provide(rust, vec!["rust-analyzer".into()]);
        let mut settings = app.parts.chrome.settings.clone();
        settings.servers[rust].command = "ra-custom".into();
        app.apply_settings(settings, Vec::new());
        assert!(app.parts.lsp.server_command(php).is_some());
        assert!(app.parts.lsp.server_command(rust).is_none());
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
        assert!(app.parts.notice.text().is_some());
        app.parts.notice.clear();
        app.configure(0);
        assert_eq!(app.parts.notice.text(), None);
        app.parts.chrome.setup.applied.clear();
        app.configure(0);
        assert!(app.parts.notice.text().is_some());
    }
}
