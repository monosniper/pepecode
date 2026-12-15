//! Чтение итога проверки окружения: строки раздела "Окружение" экрана настроек (кадр, клавиши
//! и щелчки раздела) и тесты.

use super::Need;
use crate::chrome::setup::settings_dialog::RowAction;
use crate::paint::{Control, Field};
use crate::platform::environment::{Kind, Requirement};
use crate::text::{Phrase, Text, t};

impl Need {
    /// Итог проверки окружения; `None` - проверки ещё не было.
    pub(crate) fn surveyed(&self) -> Option<&[Requirement]> {
        self.needs.as_deref()
    }

    /// Выбранная строка раздела "Окружение" и верх его колонки в пикселях.
    pub(crate) fn section(&self) -> (usize, f64) {
        (self.picked, self.scroll.top())
    }

    /// Строки раздела "Окружение" по итогу проверки.
    pub(crate) fn rows(&self) -> Vec<Field<RowAction>> {
        environment_rows(self.surveyed())
    }
}

/// Строки раздела окружения по итогу проверки `needs`: итог, кнопка проверки и нужное по
/// группам; `None` - проверки ещё не было.
fn environment_rows(needs: Option<&[Requirement]>) -> Vec<Field<RowAction>> {
    let row = |label: &str, caption: &str, control, act| Field {
        label: label.to_owned(),
        caption: caption.to_owned(),
        control,
        act,
    };
    let Some(needs) = needs else {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::need::msg::NeedMsg;
    use crate::platform::environment;
    use std::path::Path;
    use std::path::PathBuf;

    /// Всё общее на месте, нет серверов и грамматик.
    fn needs() -> Vec<Requirement> {
        let look = |name: &str| {
            let language = ["phpantom_lsp", "rust-analyzer"].contains(&name);
            (!language).then(|| PathBuf::from("/bin").join(name))
        };
        let servers = pepe_lib::lsp::registry::entries(
            &pepe_lib::config::settings::Settings::default().servers,
        );

        environment::check_environment("claude", &servers, look, |_| false, Path::new("/d"))
    }

    #[test]
    fn environment_section_sums_up_and_copies_by_click() {
        assert!(matches!(environment_rows(None)[0].control, Control::Note));
        let mut all = needs();
        for need in &mut all {
            need.found.get_or_insert_with(|| PathBuf::from("/x"));
        }
        assert_eq!(environment_rows(Some(&all))[0].label, t(Text::AllInPlace));
        let rows = environment_rows(Some(&needs()));
        let missing = needs().iter().filter(|need| need.found.is_none()).count();
        assert_eq!(rows[0].label, Phrase::Missing(missing).to_string());
        let row = rows.iter().position(|row| row.label == "php").unwrap();
        assert!(matches!(rows[row].control, Control::Mark(false)));
        assert!(
            matches!(rows[row].act, RowAction::Copy(_)),
            "строка php не копирует"
        );
        let (mut app, _events) = crate::app::tests::headless();
        app.send(NeedMsg::Survey);
        app.send(NeedMsg::Surveyed(needs()));
        app.send(NeedMsg::Row { row });
        let copied = Phrase::CopiedText(&"tools/grammars.py").to_string();
        assert_eq!(crate::app::tests::notice(&app), Some(copied.as_str()));
    }
}
