//! Строка ввода.

pub(crate) mod msg;

use msg::{PromptAnswer, PromptMsg};

pub(crate) struct Prompt {
    text: String,
}

impl Prompt {
    fn handle(&mut self, msg: PromptMsg, fx: &mut Fx<Prompt>) {
        if let PromptMsg::Ask { asker } = msg {
            let text = self.text.clone();
            fx.update(&asker, PromptAnswer::Typing { text, with: None, seq: 1 });
            fx.answer(asker, PromptAnswer::Typing { text: String::new(), with: None, seq: 2 });
        }
    }
}
