//! Раздел настроек "Окружение": что нужно редактору из системы, найдено ли и как поставить.

use crate::app::ChromeEvent;
use std::path::Path;

use super::RowAction;
use crate::app::{App, Event};
use crate::chrome::status::BackgroundWork;
use crate::paint::{Control, Field};
use crate::platform::environment::{self, Kind, Requirement};
use crate::text::{Phrase, Text, t};

impl App {
    /// Проверяет окружение в фоне; итог приходит событием `EnvironmentChecked` и помнится до конца
    /// работы редактора.
    pub(crate) fn check_environment(&mut self) {
        if self.busy.has(BackgroundWork::CheckingEnvironment) {
            return;
        }
        let claude = self.chrome.settings.claude.clone();
        let servers = crate::lsp::registry::entries(&self.chrome.settings.servers);
        let home = crate::platform::home().unwrap_or_default();
        let data = crate::platform::data().unwrap_or_default();
        self.begin(BackgroundWork::CheckingEnvironment);
        self.proxy.clone().spawn(move || {
            let look = |name: &str| crate::infra::process::tool(name, &home);
            Event::Chrome(ChromeEvent::EnvironmentChecked(
                environment::check_environment(&claude, &servers, look, Path::is_file, &data),
            ))
        });
    }

    /// Открыт проект: окружение проверяется один раз, нехватки проекта спрашиваются по нему.
    pub(crate) fn survey_project(&mut self) {
        match self.chrome.setup.needs.is_some() {
            true => self.needs_surveyed(),
            false => self.check_environment(),
        }
    }

    /// Пришёл итог проверки окружения.
    pub(crate) fn environment_checked(&mut self, needs: Vec<Requirement>) {
        self.chrome.setup.needs = Some(needs);
        self.needs_surveyed();
        self.redraw();
    }

    /// Строка `index` раздела окружения нажата: в буфер обмена - найденный путь или команда
    /// установки.
    pub(super) fn copy_need(&mut self, index: usize) {
        let Some(need) = (self.chrome.setup.needs.as_ref()).and_then(|needs| needs.get(index))
        else {
            return;
        };
        let text = match &need.found {
            Some(path) => path.display().to_string(),
            None => need.install.clone(),
        };
        if let Some(clipboard) = &self.clipboard {
            clipboard.copy(text.clone());
        }
        self.done(Phrase::CopiedText(&text).to_string());
    }
}

impl crate::chrome::Chrome {
    /// Строки раздела окружения: итог, кнопка проверки и нужное по группам.
    pub(super) fn environment_rows(&self) -> Vec<Field<RowAction>> {
        let row = |label: &str, caption: &str, control, act| Field {
            label: label.to_owned(),
            caption: caption.to_owned(),
            control,
            act,
        };
        let Some(needs) = &self.setup.needs else {
            return vec![row(
                t(Text::WorkCheckingEnvironment),
                "",
                Control::Note,
                RowAction::Nothing,
            )];
        };
        let total = needs.iter().filter(|need| need.found.is_none()).count();
        let summary = match total {
            0 => t(Text::AllInPlace).to_owned(),
            count => Phrase::Missing(count).to_string(),
        };
        let mut rows = vec![
            row(&summary, "", Control::Group, RowAction::Nothing),
            row(
                t(Text::Recheck),
                t(Text::RecheckNote),
                Control::Button(t(Text::Recheck).into()),
                RowAction::Survey,
            ),
        ];
        let groups = [
            (t(Text::Programs), Kind::Program),
            (t(Text::LanguageServers), Kind::Server),
            (t(Text::Grammars), Kind::Grammar),
        ];
        for (label, kind) in groups {
            rows.push(row(label, "", Control::Group, RowAction::Nothing));
            for (index, need) in needs.iter().enumerate() {
                if need.kind != kind {
                    continue;
                }
                let detail = match &need.found {
                    Some(path) => path.display().to_string(),
                    None => need.install.clone(),
                };
                let caption = format!("{} · {detail}", need.purpose);
                let control = Control::Mark(need.found.is_some());
                rows.push(row(&need.name, &caption, control, RowAction::Copy(index)));
            }
        }
        rows.push(row(
            t(Text::GrammarsNote),
            "",
            Control::Note,
            RowAction::Nothing,
        ));
        rows.push(row(
            t(Text::EnvironmentNote),
            "",
            Control::Note,
            RowAction::Nothing,
        ));

        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Всё общее на месте, нет серверов и грамматик.
    fn needs() -> Vec<Requirement> {
        let look = |name: &str| {
            let language = ["phpantom_lsp", "rust-analyzer"].contains(&name);
            (!language).then(|| PathBuf::from("/bin").join(name))
        };
        let servers =
            crate::lsp::registry::entries(&crate::chrome::settings::Settings::default().servers);

        environment::check_environment("claude", &servers, look, |_| false, Path::new("/d"))
    }

    #[test]
    fn environment_section_sums_up_and_copies_by_click() {
        let (mut app, _events) = crate::app::tests::headless();
        assert!(matches!(
            app.chrome.environment_rows()[0].control,
            Control::Note
        ));
        let mut all = needs();
        for need in &mut all {
            need.found.get_or_insert_with(|| PathBuf::from("/x"));
        }
        app.environment_checked(all);
        assert_eq!(app.chrome.environment_rows()[0].label, t(Text::AllInPlace));
        app.environment_checked(needs());
        let rows = app.chrome.environment_rows();
        let missing = needs().iter().filter(|need| need.found.is_none()).count();
        assert_eq!(rows[0].label, Phrase::Missing(missing).to_string());
        let php = rows.iter().find(|row| row.label == "php").unwrap();
        assert!(matches!(php.control, Control::Mark(false)));
        let RowAction::Copy(index) = php.act else {
            panic!("строка php не копирует");
        };
        app.copy_need(index);
        assert_eq!(
            app.notice,
            Some(Phrase::CopiedText(&"tools/grammars.py").to_string())
        );
    }
}
