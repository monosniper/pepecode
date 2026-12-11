//! Сообщения `Nav`: ссылка и слово под указателем с Ctrl, подсказка о переходе; переходы,
//! иерархия и места идут старым путём (Т8).

use std::borrow::Cow;

use pepe_core::Cursor;

use crate::app::ask::{Message, Ticket};

/// Сообщение переходам.
#[derive(Debug)]
pub(crate) enum NavMsg {
    /// Указатель двинулся или сменились модификаторы: точка окна `at`, место текста под ним
    /// (`pointed`, по карте прошлого кадра); `held` - Ctrl зажат над текстом, ничего не тянут.
    Pointer {
        at: (f64, f64),
        pointed: Option<Cursor>,
        held: bool,
    },
    /// Короткая подсказка о переходе у курсора.
    Tip(Cow<'static, str>),
    /// Ответ серверов.
    Answered(Ticket, crate::app::Answer),
}

impl Message for NavMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(NavMsg::Answered(ticket, answer))
    }
}
