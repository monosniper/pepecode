//! Клавиша -> сообщение.

mod layer;

use crate::editor::texts::msg::TextsMsg;

impl super::Keymap {
    fn key(&self, cx: &Cx, code: u32, fx: &mut Fx<Self>) {
        fx.to(TextsMsg::Drop(Vec::new()));
    }
}
