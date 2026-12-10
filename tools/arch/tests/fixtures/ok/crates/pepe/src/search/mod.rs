//! Поиск.

pub(crate) mod msg;

use crate::app::effect::Fact;
use crate::search::prompt::msg::PromptMsg;

pub(crate) struct Search {
    found: Vec<u64>,
}

impl Search {
    fn find(&mut self, fx: &mut Fx<Search>) {
        let (ticket, asker) = fx.ask::<Prompt>();
        fx.to(PromptMsg::Ask { asker });
        fx.to(PromptMsg::Close(ticket));
    }

    fn on_fact(&mut self, fact: &Fact, fx: &mut Fx<Search>) {
        match fact {
            Fact::Opened(_) | Fact::Resynced(_) => self.found.clear(),
            _ => {}
        }
    }
}
