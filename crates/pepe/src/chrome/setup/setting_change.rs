//! Строка экрана настроек выбрана (C21 шаг 10): новое значение настройки или действие строки.

use crate::app::{Cx, Fx};
use crate::chrome::need::msg::NeedMsg;
use crate::chrome::setup::settings_dialog::{ENVIRONMENT, sections::Around};
use crate::config::msg::ConfigMsg;
use crate::{
    chrome::{
        setup::Setup,
        setup::settings_dialog::{RowAction, rows::script},
    },
    config::settings,
    lang::syntax::Language,
    paint, theme,
};

/// Что делать по строке настроек.
#[derive(PartialEq)]
enum Change {
    /// Записать значение ключа.
    Store(String, String),
    OpenSettings,
    /// Открыть поле узла GitLab с нынешним значением.
    Edit(String),
    Connectors,
    /// Открыть код проверки: путь сценария, `None` - команда без сценария.
    CheckCode(Option<String>),
    AddCheck,
    Nothing,
}

impl Setup {
    /// Строка `row` раздела `section`: значение на шаг `step` (или карточка `card`) дальше
    /// нынешнего либо действие строки. Строку раздела "Окружение" решает `Need`.
    pub(super) fn change(
        &mut self,
        (section, row): (usize, usize),
        (step, card): (isize, Option<usize>),
        cx: &Cx,
        fx: &mut Fx<Self>,
    ) {
        if section == ENVIRONMENT {
            return fx.to(NeedMsg::Row { row });
        }
        let bare = Around {
            keys: &|_| String::new(),
            lsp: None,
            typed_gitlab: None,
        };
        let rows = self.setup_rows(section, &cx.settings, &bare);
        let Some(act) = rows.get(row).map(|field| field.act) else {
            return;
        };
        match self.setting_change(act, step, card, &cx.settings) {
            Change::Store(key, value) => fx.to(ConfigMsg::Store(vec![(key, Some(value))])),
            Change::OpenSettings | Change::CheckCode(None) => fx.to(ConfigMsg::OpenFile),
            Change::Edit(text) => {
                self.edit_gitlab(text, fx);
                fx.redraw();
            }
            Change::Connectors => self.connect(cx, fx),
            Change::CheckCode(Some(path)) => {
                self.close(fx);
                fx.to(ConfigMsg::OpenCheck(path));
            }
            Change::AddCheck => {
                fx.to(ConfigMsg::AddCheck);
                self.close(fx);
            }
            Change::Nothing => {}
        }
    }

    /// Строка с действием `act`: значение на шаг `step` (или карточка `card`) дальше
    /// нынешнего либо действие строки.
    /// `now` - действующие настройки.
    fn setting_change(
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
            RowAction::Gitlab => return Change::Edit(now.gitlab.clone()),
            RowAction::Connectors => return Change::Connectors,
            RowAction::CheckCode(number) => {
                return Change::CheckCode(script(&now.checks[number].command));
            }
            RowAction::AddCheck => return Change::AddCheck,
            RowAction::Survey | RowAction::Copy(_) | RowAction::Nothing => return Change::Nothing,
        };

        Change::Store(key, value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_flip_and_themes_step_round() {
        let (chrome, now) = (Setup::new(), settings::Settings::default());
        let wrap = chrome.setting_change(RowAction::Wrap, 1, None, &now);
        let on = if now.wrap { "off" } else { "on" };
        assert!(wrap == Change::Store("wrap".into(), on.into()));
        let last = theme::NAMES.len() - 1;
        let card = chrome.setting_change(RowAction::Theme, 1, Some(last), &now);
        assert!(card == Change::Store("theme".into(), theme::NAMES[last].into()));
        assert!(chrome.setting_change(RowAction::Nothing, 1, None, &now) == Change::Nothing);
    }
}
