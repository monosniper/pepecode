//! Строка ввода.

pub(crate) mod msg;

use msg::{PromptAnswer, PromptMsg};

pub(crate) struct Prompt {
    text: String,
}

impl Prompt {
    fn handle(&mut self, msg: PromptMsg, fx: &mut Fx<Prompt>) {
        if let PromptMsg::Ask { asker } = msg {
            let answer = PromptAnswer::Typing { text: self.text.clone(), with: None, seq: 1 };
            fx.answer(asker, answer);
        }
    }
}
