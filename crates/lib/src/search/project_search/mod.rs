//! Поиск по проекту: сам поиск (`scan`), строки списка найденного (`rows`) и замена (`replace`).

use std::{path::PathBuf, sync::Arc};

use crate::lang::syntax::{Span, snippets::SnippetRange};

pub mod replace;
pub mod rows;
pub mod scan;

/// Наибольшее число найденных строк в списке.
pub const MAX_LINES: usize = 1000;

/// Сколько символов самого найденного и строки с каждой его стороны остаётся в списке.
pub const CONTEXT_CHARS: usize = 200;

/// Строка длиннее стольких байт целиком не хранится.
const MAX_SOURCE_LEN: usize = 16 << 10;

/// Файл крупнее этого не просматривается.
pub const MAX_SEARCHED_FILE_SIZE: u64 = 2 << 20;

/// Найденная строка поиска по проекту.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundLine {
    pub path: PathBuf,
    /// Путь от корня проекта.
    pub name: String,
    pub line: usize,
    /// Столбец начала найденного в строке файла, в символах.
    pub column: usize,
    /// Длина найденного в строке файла, в символах; в `text` оно бывает обрезано.
    pub length: usize,
    /// Строка без отступа, пробелы в конце остаются. Длинная обрезана.
    pub text: String,
    /// Строка файла целиком, если `text` - только её часть: замену на месте найденного определяет и
    /// то, что стоит вокруг. `None` - они одинаковы или `is_source_known` ложно.
    pub source: Option<Arc<str>>,
    /// Строка файла известна целиком. Слишком длинная не хранится, и что поставит замена, без неё не
    /// узнать.
    pub is_source_known: bool,
    /// Начало и конец показанной части найденного в `text`, в символах.
    pub match_range: (usize, usize),
    /// Цвета подсветки синтаксиса строки: участки в байтах от начала `text`.
    pub colors: Vec<Span>,
    /// Где `text` лежит в строке файла: по этому месту из разбора файла берутся цвета.
    pub spot: SnippetRange,
}
