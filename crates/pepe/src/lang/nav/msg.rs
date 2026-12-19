//! Сообщения `Nav`: переходы к определению, реализациям и использованиям, ссылка и слово под
//! указателем с Ctrl, подсказка о переходе, иерархия типов и знаки у методов, списки мест.

use std::{borrow::Cow, path::PathBuf};

use pepe_core::Cursor;
use pepe_lib::nav::{hierarchy::Type, places::PlaceLine};

use crate::app::ask::{Message, Ticket};
use crate::lsp::{language_servers::Places, msg::Spot};

/// Сообщение переходам.
#[derive(Debug)]
pub(crate) enum NavMsg {
    /// Места определения, реализации или использования того, что стоит в месте `from`
    /// показанного текста (`None` - у курсора); список нескольких мест - у точки `at`.
    Define {
        method: Places,
        at: Spot,
        from: Option<Cursor>,
    },
    /// Ctrl+B и Ctrl+щелчок: ссылка под курсором - браузеру, пространство имён PHP - дереву,
    /// иначе переход к определению.
    FollowLink,
    /// Щелчок по знаку у метода строки `line` показанного текста; список мест - у точки `at`.
    MarkClick { line: usize, at: Option<(f64, f64)> },
    /// Указатель двинулся или сменились модификаторы: точка окна `at`, место текста под ним
    /// (`pointed`, по карте прошлого кадра); `held` - Ctrl зажат над текстом, ничего не тянут.
    Pointer {
        at: (f64, f64),
        pointed: Option<Cursor>,
        held: bool,
    },
    /// Короткая подсказка о переходе у курсора.
    Tip(Cow<'static, str>),
    /// Структура текста `revision` файла `file` от сервера: его типы с методами.
    Outlined {
        file: PathBuf,
        revision: u64,
        types: Vec<Type>,
    },
    /// Поток "строки мест" прочитал строки кода мест списка `id`; упавший - без строк.
    PlaceLines { id: u64, lines: Vec<PlaceLine> },
    /// Сервер закончил первый скан проекта: знаки у методов всех текстов заново.
    ServersReady,
    /// Ответ серверов или списка мест.
    Answered(Ticket, crate::app::Answer),
}

impl Message for NavMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(NavMsg::Answered(ticket, answer))
    }
}
