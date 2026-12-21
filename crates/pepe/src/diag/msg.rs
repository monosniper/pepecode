use std::path::PathBuf;

use crate::{
    exec::{Reply, work::Answer},
    popup::msg::PopupAnswer,
    servers::msg::ServerResponse,
    system::CheckResults,
};

/// Исправления, спрошенные о месте текста.
#[derive(Clone, Debug, PartialEq)]
pub struct FixRequest {
    pub path: PathBuf,
    pub revision: u64,
    /// Курсор, у которого спросили.
    pub at: (usize, usize),
}

#[derive(Debug)]
pub enum DiagMsg {
    /// Быстрые исправления у курсора текста (Alt+Enter).
    Fixes { path: PathBuf },
    /// Нажата отметка замечаний строки `line` у полосы: курсор - к её первому замечанию.
    Mark { path: PathBuf, line: usize },
    /// Итог своих проверок задания с номером `generation`.
    ChecksFinished {
        generation: u64,
        answer: Answer<CheckResults>,
    },
    /// Исправления от сервера.
    FixesReceived(FixRequest, Reply<ServerResponse>),
    /// Выбрана строка списка исправлений.
    FixChosen(FixRequest, Reply<PopupAnswer>),
    /// Правки исправления от сервера.
    FixResolved(FixRequest, Reply<ServerResponse>),
}
