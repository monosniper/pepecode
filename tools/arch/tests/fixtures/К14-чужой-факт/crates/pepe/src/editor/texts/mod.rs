//! Открытые тексты.

pub(crate) mod msg;
pub(crate) mod view;

use crate::app::ask::PartAnswer;
use crate::app::effect::Fact;
use crate::chrome::popup::msg::PopupMsg;
use msg::TextsMsg;

#[derive(Debug)]
pub(crate) struct Texts {
    open: Vec<u64>,
}

impl Texts {
    pub(crate) fn new() -> Self {
        Texts { open: Vec::new() }
    }

    fn opened(&self) -> usize {
        self.open.len()
    }
}

impl Component for Texts {
    type Answer = PartAnswer;

    fn handle(&mut self, msg: TextsMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            TextsMsg::Open { path } => {
                let (_ticket, asker) = fx.ask::<Popup>();
                fx.to(PopupMsg::Ask { asker });
                fx.fact(Fact::OpenFailed(path));
                fx.fact(Fact::Shown { path: None, other: None, covered: false });
            }
            TextsMsg::Drop(_) | TextsMsg::Answered(..) => {}
        }
    }

    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx, fx: &mut Fx<Self>) {
        if let Fact::Shown { .. } = fact {
            fx.redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reset_after_panic_texts() {
        let mut h = Scene::new().build(Order::Forward);
        h.panic_in(Part::Texts, Step::Msg("Open"));
    }
}
