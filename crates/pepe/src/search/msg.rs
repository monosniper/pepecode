//! Сообщения `Search`: поиск в показанном файле, переход и замена найденного.

use crate::app::ask::{Message, Ticket};
use crate::paint::SearchToggle;

/// Сообщение поиску.
#[derive(Debug)]
pub(crate) enum SearchMsg {
    /// Открыть строку поиска `kind`; `replace` - с полем замены.
    Open { kind: SearchKind, replace: bool },
    /// Поток поиска в файле ответил: вхождения поиска `id` в тексте номер `revision` (строка,
    /// начало и конец); упавший поток - пусто.
    Found {
        id: u64,
        revision: u64,
        found: Vec<(usize, usize, usize)>,
    },
    /// К вхождению: ближайшему от курсора (0), следующему (1) или предыдущему (-1), по кругу.
    Jump(isize),
    /// Переключатель поиска сменился: поиск заново.
    Switch(SearchToggle),
    /// Заменить выделенное вхождение и выделить следующее.
    ReplaceOne,
    /// Заменить все вхождения в показанном файле одной правкой.
    ReplaceAll,
    /// Курсоры на все вхождения; строка поиска закрывается.
    SelectFound,
    /// Ответ строки ввода.
    Answered(Ticket, crate::app::Answer),
}

/// Какой поиск спрашивает строку.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SearchKind {
    /// В показанном файле.
    Find,
    /// По проекту.
    #[expect(dead_code, reason = "поиск по проекту - Т11б")]
    Grep,
    /// Файла по имени.
    #[expect(dead_code, reason = "поиск файла по имени - Т12а")]
    File,
}

impl Message for SearchMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(SearchMsg::Answered(ticket, answer))
    }
}
