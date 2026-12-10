//! Раздел настроек "Окружение": что нужно редактору из системы, найдено ли и как поставить;
//! уведомление о нехватке нужного открытому проекту.

use crate::app::ChromeEvent;
use std::path::Path;

use super::{ENVIRONMENT, RowAction};
use crate::app::{App, Event};
use crate::chrome::status::BackgroundWork;
use crate::lang::syntax::Language;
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
        let home = crate::platform::home().unwrap_or_default();
        let data = crate::platform::data().unwrap_or_default();
        self.begin(BackgroundWork::CheckingEnvironment);
        self.proxy.clone().spawn(move || {
            let look = |name: &str| crate::infra::process::tool(name, &home);
            Event::Chrome(ChromeEvent::EnvironmentChecked(
                environment::check_environment(&claude, look, Path::is_file, &data),
            ))
        });
    }

    /// Открыт проект: о нехватке нужного ему скажется заново; окружение проверяется один раз.
    pub(crate) fn survey_project(&mut self) {
        self.chrome.setup.environment_notice = None;
        match self.chrome.setup.needs.is_some() {
            true => self.warn_environment(),
            false => self.check_environment(),
        }
    }

    /// Пришёл итог проверки окружения.
    pub(crate) fn environment_checked(&mut self, needs: Vec<Requirement>) {
        self.chrome.setup.needs = Some(needs);
        self.warn_environment();
        self.redraw();
    }

    /// Модули языков открытого проекта: файлы видимого дерева и вкладок, включённые языки.
    fn project_modules(&self) -> Vec<usize> {
        let tree = self
            .files
            .tree()
            .nodes()
            .iter()
            .map(|node| node.path.as_path());
        let tabs = self.tabs.iter().map(|editor| editor.buffer().path());
        let mut modules: Vec<usize> = (tree.chain(tabs).chain(self.tabs.planned()))
            .filter_map(Language::of)
            .map(Language::module)
            .filter(|&module| self.chrome.settings.languages[module])
            .collect();
        modules.sort_unstable();
        modules.dedup();

        modules
    }

    /// Одно уведомление за открытие проекта, если ему не хватает нужного; щелчок по нему
    /// открывает раздел окружения.
    pub(crate) fn warn_environment(&mut self) {
        let Some(needs) = &self.chrome.setup.needs else {
            return;
        };
        if self.chrome.setup.environment_notice.is_some() || !self.files.has_project() {
            return;
        }
        let count = environment::missing(needs, &self.project_modules());
        if count == 0 {
            return;
        }
        let notice = Phrase::Missing(count).to_string();
        self.chrome.setup.environment_notice = Some(notice.clone());
        self.show_notice(notice);
    }

    /// Щелчок по сообщению строки статуса: о нехватке окружения - его раздел, иначе журнал.
    pub(crate) fn notice_click(&mut self) {
        match self.notice.is_some() && self.notice == self.chrome.setup.environment_notice {
            true => self.open_setup(ENVIRONMENT),
            false => self.open_log(),
        }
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
    /// Нажимается ли сообщение строки статуса `notice`.
    pub(crate) fn notice_links(&self, notice: &str) -> bool {
        notice == crate::infra::guard::NOTICE
            || self.setup.environment_notice.as_deref() == Some(notice)
    }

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

        environment::check_environment("claude", look, |_| false, Path::new("/d"))
    }

    #[test]
    fn notice_only_when_the_project_lacks_what_its_languages_need() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        app.files.open_project(PathBuf::from("/p"));
        app.environment_checked(needs());
        assert_eq!(
            (app.notice.as_deref(), &app.chrome.setup.environment_notice),
            (None, &None)
        );
        let (mut app, _events) = crate::app::tests::with_tab("a.php", "<?php\n");
        app.files.open_project(PathBuf::from("/p"));
        app.environment_checked(needs());
        // Сервер и грамматика PHP.
        let notice = Phrase::Missing(2).to_string();
        assert_eq!(app.notice.as_deref(), Some(notice.as_str()));
        assert!(app.chrome.notice_links(&notice));
        // Второй раз за открытие проекта не говорится.
        app.notice = None;
        app.warn_environment();
        assert_eq!(app.notice, None);
        // Выключенный язык не нужен.
        let (mut app, _events) = crate::app::tests::with_tab("a.php", "<?php\n");
        app.chrome.settings.languages[Language::Php.module()] = false;
        app.files.open_project(PathBuf::from("/p"));
        app.environment_checked(needs());
        assert_eq!(app.notice, None);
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
        assert!(!app.chrome.notice_links(app.notice.as_deref().unwrap()));
    }
}
