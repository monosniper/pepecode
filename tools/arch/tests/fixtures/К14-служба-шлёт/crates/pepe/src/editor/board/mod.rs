//! Буфер обмена (служба).

pub(crate) mod msg;

use msg::{BoardAnswer, BoardMsg};

pub(crate) struct Board {
    text: String,
}

impl Board {
    fn handle(&mut self, msg: BoardMsg, fx: &mut Fx<Board>) {
        let BoardMsg::Copy { text, asker } = msg;
        self.text = text;
        fx.answer(asker, BoardAnswer::Copied);
        fx.to(NoticeMsg::Show(String::new()));
    }
}
