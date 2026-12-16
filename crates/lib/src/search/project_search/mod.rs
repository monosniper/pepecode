//! Поиск по проекту: найденная строка и её поиск (`scan`).

use std::path::PathBuf;

use crate::lang::syntax::{Span, pieces::Spot};

pub mod rows;
pub mod scan;
pub mod swap;

/// Наибольшее число найденных строк в списке.
const LINES: usize = 1000;

/// Сколько знаков строки вокруг найденного остаётся в списке.
const AROUND: usize = 200;

/// Файл крупнее этого не просматривается.
pub const BIG: u64 = 2 << 20;

/// Найденная строка поиска по проекту.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub path: PathBuf,
    /// Путь от корня проекта.
    pub name: String,
    pub line: usize,
    /// Столбец начала найденного в строке файла, в символах.
    pub column: usize,
    /// Строка без отступа и где в ней найденное: начало и конец в символах.
    pub text: String,
    pub found: (usize, usize),
    /// Цвета подсветки синтаксиса строки: участки в байтах от начала `text`.
    pub colors: Vec<Span>,
    /// Где `text` лежит в строке файла: по нему режутся цвета разбора файла.
    pub spot: Spot,
}
