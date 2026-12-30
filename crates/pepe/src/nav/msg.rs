use std::path::PathBuf;

use pepe_core::TextPosition;

use pepe_lib::{
    infra::failure::Failure,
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

/// Объявления имени `name` из подсказки о слове, которое стоит в тексте `path` в месте `at`.
#[derive(Clone, Debug, PartialEq)]
pub struct FoundDeclarations {
    pub name: String,
    /// Столбцы - в единицах UTF-16.
    pub locations: Vec<(PathBuf, TextPosition)>,
    pub path: PathBuf,
    pub at: (usize, usize),
    pub in_other_pane: bool,
}

/// Вопрос о местах: его номер, вид и место в тексте, о котором спросили.
#[derive(Clone, Debug)]
pub struct LocationsRequest {
    pub(super) serial: u64,
    pub(super) kind: LocationKind,
    pub(super) position: TextPosition,
    /// Спросили о месте курсора, а не о названном.
    pub(super) is_at_caret: bool,
    pub(super) path: PathBuf,
    pub(super) revision: u64,
}

#[derive(Debug)]
pub enum NavMsg {
    /// Ctrl+B: перейти по тому, что под курсором, - ссылке, пространству имён PHP или имени.
    GoTo,
    /// Показать у курсора подсказку другого компонента, например "исправлять нечего".
    ShowHint(String),
    /// Найти определения, реализации или использования имени в этом месте показанного текста; при
    /// `None` - у курсора.
    FindLocations(LocationKind, Option<TextPosition>),
    /// Перейти к найденным объявлениям: к одному сразу, а из нескольких выбирают в списке.
    OpenDeclarations(FoundDeclarations),
    /// Нажат значок у строки: у метода он ведёт к родителям или наследникам, у интерфейса - к
    /// реализациям.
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
    /// Каталог пространства имён PHP или `None`, если он не нашёлся.
    Namespace(Answer<Option<PathBuf>>),
    /// Открылась ли ссылка в браузере.
    Browsed(Answer<Result<(), Failure>>),
}
