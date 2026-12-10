//! Сообщения Popup.

use crate::app::ask::{Asker, Ticket};

#[derive(Debug)]
pub(crate) enum PopupMsg {
    Ask { asker: Asker<Popup> },
    Dismiss(Ticket),
}

#[derive(Debug)]
pub(crate) enum PopupAnswer {
    Pressed { button: usize, checks: Vec<bool> },
    Chosen { item: usize, aside: bool },
    Forget(usize),
    Filter(u8),
    Dismissed { replaced: bool },
}
