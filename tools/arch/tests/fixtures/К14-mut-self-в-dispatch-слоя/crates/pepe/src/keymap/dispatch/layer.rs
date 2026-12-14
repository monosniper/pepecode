//! Строки слоя: клавиша -> сообщение.

use crate::editor::texts::msg::TextsMsg;

impl super::super::Keymap {
    fn layer(&mut self, cx: &Cx, code: u32, fx: &mut Fx<Self>) {
        fx.to(TextsMsg::Drop(Vec::new()));
    }
}
