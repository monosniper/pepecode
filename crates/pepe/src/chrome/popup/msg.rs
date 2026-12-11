//! Сообщения окошек и меню (до деления `Chrome` - его вход) и их ответы спросившему.

use std::path::PathBuf;

use crate::app::ask::{Asker, Message, Ticket};
use crate::chrome::Chrome;
use crate::paint::Focus;

/// Сообщение окошкам и меню.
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

/// Ответ окошка или меню по `Asker`.
#[derive(Debug)]
pub(crate) enum PopupAnswer {
    /// Нажата кнопка окошка; `checks` - флажки его строк.
    Pressed { button: usize, checks: Vec<bool> },
    /// Выбран пункт меню; `aside` - в соседнюю панель.
    #[expect(dead_code, reason = "меню с данными - Т19а")]
    Chosen { item: usize, aside: bool },
    /// Пункт списка убран.
    #[expect(dead_code, reason = "меню с данными - Т19а")]
    Forget(usize),
    /// Фильтр меню сменён.
    #[expect(dead_code, reason = "меню с данными - Т19а")]
    Filter(u8),
    /// Окошко или меню снято без ответа.
    Dismissed,
}
