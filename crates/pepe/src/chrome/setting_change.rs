//! Строка экрана настроек выбрана: новое значение настройки или действие строки.

use crate::{
    chrome::{
        Chrome,
        settings_dialog::{RowAction, rows::script},
    },
    config::settings,
    lang::syntax::Language,
    paint,
    search::prompt::msg::PromptKind,
    theme,
};

/// Что делать по строке настроек.
#[derive(PartialEq)]
pub(crate) enum Change {
    /// Записать значение ключа.
    Store(String, String),
    OpenSettings,
    /// Открыть строку ввода значения с нынешним.
    Edit(PromptKind, String),
    Connectors,
    /// Открыть код проверки: путь сценария, `None` - команда без сценария.
    CheckCode(Option<String>),
    AddCheck,
    Survey,
    Copy(usize),
    Nothing,
}

impl Chrome {
    /// Строка с действием `act`: значение на шаг `step` (или карточка `card`) дальше
    /// нынешнего либо действие строки.
    /// `now` - действующие настройки.
    pub(crate) fn setting_change(
        &self,
        act: RowAction,
        step: isize,
        card: Option<usize>,
        now: &settings::Settings,
    ) -> Change {
        let switch = |on: bool| if on { "off" } else { "on" }.to_owned();
        // Следующее (или выбранное карточкой) имя из списка `names` после нынешнего `now`.
        let next = |names: &[&str], now: &str| {
            let at = names.iter().position(|name| *name == now).unwrap_or(0);
            let next = (at as isize + step).rem_euclid(names.len() as isize) as usize;

            names[card.unwrap_or(next)].to_owned()
        };
        let (key, value) = match act {
            RowAction::Theme => ("theme".to_owned(), next(&theme::NAMES, &now.theme_name)),
            RowAction::Style => {
                let names: Vec<&str> = theme::STYLES.iter().map(|(name, _)| *name).collect();

                ("syntax".to_owned(), next(&names, &now.syntax_name))
            }
            RowAction::FontSize | RowAction::CodeSize => {
                let (key, now) = match act {
                    RowAction::FontSize => ("font_size", (now.zoom * paint::FONT_SIZE).round()),
                    _ => ("code_size", now.code_size()),
                };
                let size = now + step as f32;
                let size = size.clamp(*settings::FONT_SIZES.start(), *settings::FONT_SIZES.end());

                (key.into(), size.to_string())
            }
            RowAction::Wrap => ("wrap".into(), switch(now.wrap)),
            RowAction::Inlays => ("inlay_hints".into(), switch(now.inlays)),
            RowAction::ChangedFolders => ("changed_folders".into(), switch(now.changed_folders)),
            RowAction::Language(module) => (
                format!("language.{}", Language::MODULES[module]),
                switch(now.languages[module]),
            ),
            RowAction::Scope => {
                let whole = card.map_or(!now.whole_project, |segment| segment == 1);
                let scope = if whole { "project" } else { "changed" };

                ("checks.scope".into(), scope.into())
            }
            RowAction::CheckSwitch(number) => {
                let check = &now.checks[number];

                (
                    format!("check.{}.enabled", check.name),
                    switch(check.enabled),
                )
            }
            RowAction::OpenSettings => return Change::OpenSettings,
            RowAction::Gitlab => return Change::Edit(PromptKind::Gitlab, now.gitlab.clone()),
            RowAction::Connectors => return Change::Connectors,
            RowAction::CheckCode(number) => {
                return Change::CheckCode(script(&now.checks[number].command));
            }
            RowAction::AddCheck => return Change::AddCheck,
            RowAction::Survey => return Change::Survey,
            RowAction::Copy(index) => return Change::Copy(index),
            RowAction::Nothing => return Change::Nothing,
        };

        Change::Store(key, value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_flip_and_themes_step_round() {
        let (chrome, now) = (Chrome::new(), settings::Settings::default());
        let wrap = chrome.setting_change(RowAction::Wrap, 1, None, &now);
        let on = if now.wrap { "off" } else { "on" };
        assert!(wrap == Change::Store("wrap".into(), on.into()));
        let last = theme::NAMES.len() - 1;
        let card = chrome.setting_change(RowAction::Theme, 1, Some(last), &now);
        assert!(card == Change::Store("theme".into(), theme::NAMES[last].into()));
        assert!(chrome.setting_change(RowAction::Nothing, 1, None, &now) == Change::Nothing);
    }
}
