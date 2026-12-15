//! Сообщения `Diag`: замечания серверов, итог своих проверок, быстрые исправления, нажатие по
//! отметке строки, указатель над текстом.

use std::path::PathBuf;

use pepe_core::Cursor;
use pepe_lib::lang::diag::{CheckResults, Problem};

use crate::app::ask::{Message, Ticket};

/// Сообщение замечаниям.
#[derive(Debug)]
pub(crate) enum DiagMsg {
    /// Замечания сервера с номером запуска `server` о файле `file` (пустые - замечаний нет).
    Diagnosed {
        server: u64,
        file: PathBuf,
        problems: Vec<Problem>,
    },
    /// Сервер с номером запуска `id` остановлен: его замечания забыты.
    ServerGone { id: u64 },
    /// Итог своих проверок; упавший поток - пустой итог.
    Checked(CheckResults),
    /// Быстрые исправления у курсора (Alt+Enter).
    OfferFixes,
    /// Нажатие по отметке строки `line`: курсор к её первому замечанию.
    MarkClick(usize),
    /// Указатель двинулся: место текста под ним (`pointed`, по карте прошлого кадра),
    /// `over_text` - над свободной зоной текста, `marked` - подсказка отметки строки под ним и
    /// ошибка ли в ней, `at` - точка области.
    Pointer {
        pointed: Option<Cursor>,
        over_text: bool,
        marked: Option<(String, bool)>,
        at: (f64, f64),
    },
    /// Ответы серверов и меню исправлений.
    Answered(Ticket, crate::app::Answer),
}

impl Message for DiagMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(DiagMsg::Answered(ticket, answer))
    }
}
