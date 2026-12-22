use std::sync::Arc;

use pepe_lib::platform::environment::Kind;
use pepe_ui::{
    draw::parts::{Control, SettingRow},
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
pub enum RequirementRowAction {
    Nothing,
    /// Проверить окружение заново.
    Recheck,
    /// Путь или команду установки нужного с этим номером - в буфер обмена.
    Copy(usize),
}

/// Строки раздела "Окружение" экрана настроек по итогу проверки `requirements`: итог, кнопка проверки
/// и нужное по группам; `None` - проверки ещё не было.
pub fn requirement_rows(
    requirements: Option<&[Requirement]>,
) -> Vec<SettingRow<RequirementRowAction>> {
    let row = |label: &str, caption: &str, control, act| SettingRow {
        label: label.to_owned(),
        caption: caption.to_owned(),
        control,
        action: act,
    };
    let Some(requirements) = requirements else {
        return vec![row(
            t(UiText::WorkCheckingEnvironment),
            "",
            Control::Note,
            RequirementRowAction::Nothing,
        )];
    };
    let total = requirements
        .iter()
        .filter(|requirement| requirement.found.is_none())
        .count();
    let summary = match total {
        0 => t(UiText::AllInPlace).to_owned(),
        count => Phrase::Missing(count).to_string(),
    };
    let mut rows = vec![
        row(&summary, "", Control::Group, RequirementRowAction::Nothing),
        row(
            t(UiText::Recheck),
            t(UiText::RecheckNote),
            Control::Button(t(UiText::Recheck).into()),
            RequirementRowAction::Recheck,
        ),
    ];
    let groups = [
        (t(UiText::Programs), Kind::Program),
        (t(UiText::LanguageServers), Kind::Server),
        (t(UiText::Grammars), Kind::Grammar),
    ];
    for (label, kind) in groups {
        rows.push(row(
            label,
            "",
            Control::Group,
            RequirementRowAction::Nothing,
        ));
        for (index, requirement) in requirements.iter().enumerate() {
            if requirement.kind != kind {
                continue;
            }
            let detail = match &requirement.found {
                Some(path) => path.display().to_string(),
                None => requirement.install.clone(),
            };
            let caption = format!("{} · {detail}", requirement.purpose);
            let control = Control::StatusIcon(requirement.found.is_some());
            rows.push(row(
                &requirement.name,
                &caption,
                control,
                RequirementRowAction::Copy(index),
            ));
        }
    }
    rows.push(row(
        t(UiText::GrammarsNote),
        "",
        Control::Note,
        RequirementRowAction::Nothing,
    ));
    rows.push(row(
        t(UiText::EnvironmentNote),
        "",
        Control::Note,
        RequirementRowAction::Nothing,
    ));

    rows
}
