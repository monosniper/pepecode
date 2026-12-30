use std::{ops::Range, path::PathBuf, sync::Arc};

use pepe_core::TextPosition;
use pepe_lib::{
    hints::{hover::InfoLine, hover_names::HoverName},
    infra::failure::Failure,
    lang::syntax::Language,
    lsp::SignatureTrigger,
};
use pepe_ui::draw::DocBlock;

use super::view::Declarations;
use crate::{
    exec::{Reply, work::Answer},
    servers::msg::ServerResponse,
};

/// Слово текста под указателем.
#[derive(Clone, Debug, PartialEq)]
pub struct HoveredWord {
    pub path: PathBuf,
    pub revision: u64,
    /// Верх и левый край видимой части текста в тот момент.
    pub scroll: Option<(u64, u64)>,
    pub line: usize,
    /// Первый символ слова.
    pub column: usize,
}

/// Место, у которого спросили параметры вызова.
#[derive(Clone, Debug, PartialEq)]
pub struct SignaturePosition {
    pub path: PathBuf,
    pub revision: u64,
    pub at: TextPosition,
}

#[derive(Debug)]
pub enum HintsMsg {
    HoverAnswered(HoveredWord, Reply<ServerResponse>),
    /// Готовы раскрашенные строки ответа о слове; строка - его разметка.
    HoverLinesReady(HoveredWord, String, Answer<Arc<[InfoLine]>>),
    /// Место объявления слова, о котором сервер ответил без описания.
    DeclarationFound(HoveredWord, Reply<ServerResponse>),
    /// Описание над объявлением слова.
    DeclarationRead(HoveredWord, Answer<Option<String>>),
    /// Символы проекта с именем из подсказки.
    NameFound(HoverName, Reply<ServerResponse>),
    /// Места объявлений имени из подсказки.
    NameLocated(HoverName, Answer<Declarations>),
    /// Спросить параметры вызова у курсора текста с фокусом.
    Signature(SignatureTrigger),
    SignatureAnswered(SignaturePosition, Reply<ServerResponse>),
    /// Ответ о подсказках в коде: файл, строки, о которых спросили, и язык.
    InlaysAnswered((PathBuf, Range<usize>, Language), Reply<ServerResponse>),
    /// Докблоки текста этой ревизии найдены заново после правки.
    DocblocksFound(PathBuf, u64, Answer<Arc<Vec<DocBlock>>>),
    /// Щелчок по докблоку или его значку; число - первая строка блока.
    ToggleDoc(PathBuf, usize),
    /// Щелчок по ссылке оформленного докблока, который начинается со строки `line`.
    Link {
        path: PathBuf,
        line: usize,
        url: String,
    },
    /// Показать все докблоки текста с фокусом исходным текстом (`is_raw`) или оформленными.
    Docs {
        is_raw: bool,
    },
    /// Открылась ли ссылка в браузере.
    Browsed(String, Answer<Result<(), Failure>>),
}
