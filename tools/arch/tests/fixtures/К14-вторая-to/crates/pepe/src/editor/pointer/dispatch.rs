//! Нажатия -> сообщения.

use crate::editor::texts::msg::TextsMsg;
use crate::keymap::msg::KeymapMsg;

impl super::Mouse {
    fn text_press(&self, cx: &Cx, at: (f64, f64), fx: &mut Fx<Self>) {
        fx.to(TextsMsg::Drop(Vec::new()));
        fx.to(TextsMsg::Drop(Vec::new()));
    }

    fn back(&self, fx: &mut Fx<Self>) {
        fx.to(KeymapMsg::Act { act: Act::Back });
        fx.to(TextsMsg::Drop(Vec::new()));
    }
}
