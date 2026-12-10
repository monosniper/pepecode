use crate::editor::texts::msg::TextsMsg;

fn f(fx: &mut Fx<Keymap>) {
    fx.to(TextsMsg::Drop(Vec::new()));
}
