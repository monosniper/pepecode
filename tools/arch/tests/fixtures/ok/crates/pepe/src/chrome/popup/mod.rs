//! Меню и окошки (служба).

pub(crate) mod msg;

use crate::keymap::msg::KeymapMsg;
use msg::{PopupAnswer, PopupMsg};

pub(crate) struct Popup {
    open: bool,
}

impl Popup {
    fn handle(&mut self, msg: PopupMsg, fx: &mut Fx<Popup>) {
        match msg {
            PopupMsg::Ask { asker } => fx.answer(asker, PopupAnswer::Dismissed),
            PopupMsg::Dismiss(_) => fx.to(KeymapMsg::Act { act: Act::Back }),
        }
    }
}
