use std::path::PathBuf;

use crate::{
    exec::{Reply, work::Answer},
    popup::msg::PopupAnswer,
    servers::msg::ServerResponse,
    system::CheckResults,
};

/// Место текста, об исправлениях у которого спросили.
#[derive(Clone, Debug, PartialEq)]
pub struct FixRequest {
    pub path: PathBuf,
    pub revision: u64,
    /// Место курсора в момент вопроса.
    pub at: (usize, usize),
}

#[derive(Debug)]
pub enum DiagMsg {
    /// Показать быстрые исправления у курсора текста (Alt+Enter).
    Fixes { path: PathBuf },
    /// Нажата отметка замечаний строки `line` у полосы прокрутки.
    Mark { path: PathBuf, line: usize },
    /// Убрать подсказку о замечании под указателем: подсказку закрыл щелчок в ней.
    HideHoveredProblem,
    /// Итог задания проверок с номером `generation`.
    ChecksFinished {
        generation: u64,
        answer: Answer<CheckResults>,
    },
    /// Исправления от сервера.
    FixesReceived(FixRequest, Reply<ServerResponse>),
    /// Выбрана строка списка исправлений.
    FixChosen(FixRequest, Reply<PopupAnswer>),
    /// Сервер прислал правки выбранного исправления.
    FixResolved(FixRequest, Reply<ServerResponse>),
}
