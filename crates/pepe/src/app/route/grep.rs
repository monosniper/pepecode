//! Старый путь мыши у окошка поиска по проекту (до Т21г, Т21б): нажатие в список и окошко,
//! протяжка выделения в предпросмотре.

use pepe_core::Command;

use crate::{
    app::App,
    editor::texts::msg::{On, ScrollAfter, TextsMsg},
    keymap::msg::Gesture,
    paint::{Sheet, Target, Zone},
    search::msg::SearchMsg,
    search::prompt::msg::PromptMsg,
};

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

    /// Указатель двинулся при зажатой кнопке в предпросмотре: выделение тянется за ним.
    pub(crate) fn pull_peek(&mut self) {
        if !self.parts.mouse.peek_dragged() {
            return;
        }
        let at = (self.parts.mouse.window().x, self.parts.mouse.window().y);
        if let Some((Sheet::Peek, cursor)) = self.painter.locate_at(at) {
            self.send(TextsMsg::Apply {
                on: On::Peek,
                command: Command::Place {
                    cursor,
                    select: true,
                },
                scroll: ScrollAfter::Stay,
            });
        }
    }
}
