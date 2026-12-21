use std::sync::Arc;

use pepe_lib::platform::environment::Kind;
use pepe_ui::{
    draw::pen::{Control, SettingRow},
    text::{Phrase, UiText, t},
};

use crate::{
    exec::{SinglePublisher, ViewType},
    system::Requirement,
};

/// Что из нужного редактору есть на машине; `None` - проверки ещё не было.
pub struct Environment;

impl ViewType for Environment {
    type Publisher = SinglePublisher<super::Requirements>;
    type Id = ();
    type Value = Option<Arc<[Requirement]>>;
}

/// Что делает строка раздела "Окружение".
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Nothing,
    /// Проверить окружение заново.
    Recheck,
    /// Путь или команду установки нужного с этим номером - в буфер обмена.
    Copy(usize),
}

/// Строки раздела "Окружение" экрана настроек по итогу проверки `needs`: итог, кнопка проверки
/// и нужное по группам; `None` - проверки ещё не было.
pub fn rows(needs: Option<&[Requirement]>) -> Vec<SettingRow<Row>> {
    let row = |label: &str, caption: &str, control, act| SettingRow {
        label: label.to_owned(),
        caption: caption.to_owned(),
        control,
        action: act,
    };
    let Some(needs) = needs else {
        return vec![row(
            t(UiText::WorkCheckingEnvironment),
            "",
            Control::Note,
            Row::Nothing,
        )];
    };
    let total = needs.iter().filter(|need| need.found.is_none()).count();
    let summary = match total {
        0 => t(UiText::AllInPlace).to_owned(),
        count => Phrase::Missing(count).to_string(),
    };
    let mut rows = vec![
        row(&summary, "", Control::Group, Row::Nothing),
        row(
            t(UiText::Recheck),
            t(UiText::RecheckNote),
            Control::Button(t(UiText::Recheck).into()),
            Row::Recheck,
        ),
    ];
    let groups = [
        (t(UiText::Programs), Kind::Program),
        (t(UiText::LanguageServers), Kind::Server),
        (t(UiText::Grammars), Kind::Grammar),
    ];
    for (label, kind) in groups {
        rows.push(row(label, "", Control::Group, Row::Nothing));
        for (index, need) in needs.iter().enumerate() {
            if need.kind != kind {
                continue;
            }
            let detail = match &need.found {
                Some(path) => path.display().to_string(),
                None => need.install.clone(),
            };
            let caption = format!("{} · {detail}", need.purpose);
            let control = Control::StatusIcon(need.found.is_some());
            rows.push(row(&need.name, &caption, control, Row::Copy(index)));
        }
    }
    rows.push(row(
        t(UiText::GrammarsNote),
        "",
        Control::Note,
        Row::Nothing,
    ));
    rows.push(row(
        t(UiText::EnvironmentNote),
        "",
        Control::Note,
        Row::Nothing,
    ));

    rows
}
