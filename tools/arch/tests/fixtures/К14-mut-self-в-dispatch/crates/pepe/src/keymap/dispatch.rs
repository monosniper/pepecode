//! Клавиша -> сообщение.

use crate::editor::texts::msg::TextsMsg;

impl super::Keymap {
    fn key(&mut self, cx: &Cx, code: u32, fx: &mut Fx<Self>) {
        fx.to(TextsMsg::Drop(Vec::new()));
    }
}
