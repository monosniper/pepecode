//! Сообщения `Chrome`: окошко-вопрос (до деления `Chrome` - его вход, окошки - Т19б).

use std::path::PathBuf;

use crate::app::ask::{Asker, Message, Ticket};
use crate::chrome::Chrome;
use crate::paint::Focus;

/// Сообщение окошкам.
#[derive(Debug)]
pub(crate) enum ChromeMsg {
    /// Окошко-вопрос вместо открытого (прежнему спросившему - `Dismissed`), меню снято; ответ -
    /// `Pressed` или `Dismissed` по `asker`.
    Ask {
        question: Question,
        focus: Focus,
        asker: Asker<Chrome>,
    },
}

/// О чём спрашивает окошко.
#[derive(Debug)]
pub(crate) enum Question {
    /// Закрыть тексты с несохранёнными правками: сохранить / не сохранять / отмена.
    Unsaved(Vec<PathBuf>),
}

impl Message for ChromeMsg {
    fn answered(_: Ticket, _: crate::app::Answer) -> Option<Self> {
        None
    }
}
