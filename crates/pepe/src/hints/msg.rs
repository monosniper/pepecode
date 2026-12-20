use std::{ops::Range, path::PathBuf};

use pepe_core::Cursor;
use pepe_lib::{lang::syntax::Language, lsp::Call};

use crate::{
    exec::{Reply, work::Answer},
    servers::msg::Told,
};

/// Слово текста под указателем.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub path: PathBuf,
    pub revision: u64,
    /// Верх и левый край видимого, при которых слово под указателем.
    pub scroll: Option<(u64, u64)>,
    pub line: usize,
    /// Первый символ слова.
    pub column: usize,
}

/// Место, о параметрах у которого спросили.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub path: PathBuf,
    pub revision: u64,
    pub at: Cursor,
}

#[derive(Debug)]
pub enum HintsMsg {
    Answered(Word, Reply<Told>),
    /// Подсказка параметров у курсора текста с клавишами.
    Signature(Call),
    Signed(Spot, Reply<Told>),
    /// Ответ о подсказках в коде строк текста языка.
    Inlaid((PathBuf, Range<usize>, Language), Reply<Told>),
    /// Щелчок по докблоку текста с первой строкой или по его знаку.
    ToggleDoc(PathBuf, usize),
    /// Щелчок по ссылке оформленного докблока текста с первой строкой `line`.
    Link {
        path: PathBuf,
        line: usize,
        url: String,
    },
    /// Все докблоки текста с клавишами - исходным текстом при `raw`, иначе оформленными.
    Docs {
        raw: bool,
    },
    /// Браузер открыл адрес ссылки карточки или отказал.
    Browsed(String, Answer<Result<(), String>>),
}
