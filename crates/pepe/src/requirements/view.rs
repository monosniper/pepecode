use std::sync::Arc;

use pepe_core::visible_path;

use pepe_lib::platform::environment::Kind;
use pepe_ui::{
    draw::parts::{Control, SettingRow},
    text::{Phrase, UiText, t},
};

use crate::{
    exec::{SinglePublisher, ViewType},
    system::{Installable, Requirement},
};

/// Нужные редактору программы и какие из них нашлись; `None` - проверка ещё не закончилась.
pub struct Environment;

impl ViewType for Environment {
    type Publisher = SinglePublisher<super::Requirements>;
    type Id = ();
    type Value = Option<Arc<[Requirement]>>;
}

/// Программы, которые сейчас ставятся по просьбам компонентов.
pub struct Installations;

impl ViewType for Installations {
    type Publisher = SinglePublisher<super::Requirements>;
    type Id = ();
    type Value = Vec<Installable>;
}

/// Что делает строка раздела "Окружение".
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RequirementRowAction {
    Nothing,
    /// Проверить окружение заново.
    Recheck,
    /// Скопировать путь или команду установки программы с этим номером.
    Copy(usize),
}

/// Строки раздела "Окружение" экрана настроек: итог, кнопка проверки и программы по группам. При
/// `None` проверка ещё не закончилась.
pub fn requirement_rows(
    requirements: Option<&[Requirement]>,
) -> Vec<SettingRow<RequirementRowAction>> {
    let row = |label: &str, caption: &str, control, action| SettingRow {
        label: label.to_owned(),
        caption: caption.to_owned(),
        control,
        action,
    };
    let Some(requirements) = requirements else {
        return vec![row(
            t(UiText::WorkCheckingEnvironment),
            "",
            Control::Note,
            RequirementRowAction::Nothing,
        )];
    };
    let missing_count = requirements
        .iter()
        .filter(|requirement| requirement.path.is_none())
        .count();
    let summary = match missing_count {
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
            let detail = match &requirement.path {
                Some(path) => visible_path(path).into_text(),
                None => requirement.install.clone(),
            };
            let caption = format!("{} · {detail}", requirement.purpose);
            let control = Control::StatusIcon(requirement.path.is_some());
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
