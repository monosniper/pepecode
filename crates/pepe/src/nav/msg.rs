use std::path::PathBuf;

use pepe_core::TextPosition;

use pepe_lib::{
    lsp::LocationKind,
    nav::{hierarchy::HierarchyStep, locations::LocationLine},
};

use crate::{
    exec::{Reply, work::Answer},
    highlighting::msg::FileLineColors,
    popup::msg::PopupAnswer,
    servers::msg::ServerResponse,
};

/// Слово под указателем с Ctrl, о котором спросили: файл, ревизия, строка, начало и конец.
#[derive(Clone, Debug, PartialEq)]
pub struct CtrlWord {
    pub path: PathBuf,
    pub revision: u64,
    pub line: usize,
    pub start: usize,
    pub end: usize,
}

/// Вопрос о местах: номер, вид, место вопроса и текст, о котором спросили.
#[derive(Clone, Debug)]
pub struct LocationsRequest {
    pub(super) serial: u64,
    pub(super) kind: LocationKind,
    pub(super) from: TextPosition,
    pub(super) path: PathBuf,
    pub(super) revision: u64,
}

#[derive(Debug)]
pub enum NavMsg {
    /// Ctrl+B: ссылка под курсором - браузеру, пространство имён PHP - дереву, иначе определение.
    GoTo,
    /// Подсказка у курсора показанного текста от другого владельца ("исправлять нечего").
    ShowHint(String),
    /// Места вида в месте показанного текста, без него - у курсора.
    FindLocations(LocationKind, Option<TextPosition>),
    /// Нажат значок у строки текста: у метода - его родители или наследники, у интерфейса - его
    /// реализации.
    MethodIconPressed { path: PathBuf, line: usize },
    /// Ответ серверов о местах.
    LocationsFound(LocationsRequest, Reply<ServerResponse>),
    /// Ответ о слове под указателем с Ctrl.
    CtrlWordAnswered(CtrlWord, Reply<ServerResponse>),
    /// Ответ о шаге иерархии типов.
    HierarchyAnswered(HierarchyStep, Reply<ServerResponse>),
    /// Выбор в списке мест `id`.
    LocationPicked(u64, Reply<PopupAnswer>),
    /// Строки кода мест списка `id`.
    LinesRead(u64, Answer<Vec<LocationLine>>),
    /// Цвета строк файла для списка `id`.
    ColorsReceived {
        id: u64,
        path: PathBuf,
        reply: Reply<FileLineColors>,
    },
    /// Каталог пространства имён PHP найден или его нет.
    Namespace(Answer<Option<PathBuf>>),
    /// Ссылку не открыть: почему.
    Browsed(Answer<Result<(), String>>),
}
