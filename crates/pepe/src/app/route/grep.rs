//! Старый путь мыши у окошка поиска по проекту (до Т21г): нажатие в список и окошко.

use crate::{
    app::App,
    paint::{Target, Zone},
    search::msg::SearchMsg,
    search::prompt::msg::PromptMsg,
};
use pepe_lib::keymap::Gesture;

impl App {
    /// Нажатие при открытом окошке поиска по проекту мимо его кнопок и предпросмотра: строка
    /// списка, поле (клавиши - ему); мимо окошка (его закрыл `PromptMsg::Outside`) - дальше.
    /// `true` - нажатие взято.
    pub(crate) fn grep_press(&mut self) -> bool {
        match self.parts.mouse.hovered_target() {
            Target::Line(row) => {
                let shift = Gesture::Aside.held(self.parts.mouse.mods());
                self.send(PromptMsg::KeysTo { field: true });
                self.send(SearchMsg::LinePress { row, shift });
            }
            _ if self.parts.mouse.zone() == Zone::Float => {
                self.send(PromptMsg::KeysTo { field: true });
            }
            _ => return false,
        }

        true
    }
}
