//! Поиск по проекту: сам поиск (`scan`), строки списка найденного (`rows`) и замена (`replace`).

use std::path::PathBuf;

use crate::lang::syntax::{Span, snippets::SnippetRange};

pub mod replace;
pub mod rows;
pub mod scan;

/// Наибольшее число найденных строк в списке.
pub const MAX_LINES: usize = 1000;

/// Сколько символов строки вокруг найденного остаётся в списке.
const CONTEXT_CHARS: usize = 200;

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
    /// Строка без отступа.
    pub text: String,
    /// Начало и конец найденного в `text`, в символах.
    pub found: (usize, usize),
    /// Цвета подсветки синтаксиса строки: участки в байтах от начала `text`.
    pub colors: Vec<Span>,
    /// Где `text` лежит в строке файла: по этому месту из разбора файла берутся цвета.
    pub spot: SnippetRange,
}
