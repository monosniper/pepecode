//! Маршрутизация просьб к компонентам: из представлений других компонентов собираются
//! сообщения, которые компоненту нужны целиком.

use super::App;
use crate::editor::texts::msg::TextsMsg;
use crate::{app::screen, frame::derive, search::prompt::msg::PromptKind};

impl App {
    /// Сообщение компоненту сеанса.
    pub(crate) fn project(&mut self, message: crate::project::welcome::Project) {
        self.send(message);
    }

    /// Клавиша на стартовом экране: видно столько строк недавних, сколько входит в область
    /// редактора.
    pub(crate) fn welcome_key(&mut self, press: &crate::keymap::msg::Press) -> bool {
        let Some((area, scale)) = derive::sheet(
            &self.parts,
            screen(&self.surface),
            self.parts.panes.active(),
        ) else {
            return true;
        };
        let fit = crate::paint::welcome_fit(area.height, scale);
        let (act, repeat) = (press.act, press.repeat);
        self.project(crate::project::welcome::Project::WelcomeKey { act, repeat, fit });

        true
    }

    /// Нажатие на пункт пустого редактора `item`: то же, что его сочетание.
    pub(crate) fn empty_click(&mut self, item: crate::paint::EmptyItem) {
        match item {
            crate::paint::EmptyItem::File => self.ask(PromptKind::File),
            crate::paint::EmptyItem::Grep => self.send(crate::search::msg::SearchMsg::Open {
                kind: crate::search::msg::SearchKind::Grep,
                replace: false,
            }),
        }
    }

    /// Щелчок по сообщению о внутренней ошибке: журнал открывается вкладкой.
    pub(crate) fn open_log(&mut self) {
        if let Some(state) = crate::platform::state() {
            self.acted();
            let how = crate::editor::texts::msg::How::jump(self.records(), false);
            let path = state.join("pepe.log");
            self.send(TextsMsg::Open {
                path,
                at: None,
                how,
            });
        }
    }
}
