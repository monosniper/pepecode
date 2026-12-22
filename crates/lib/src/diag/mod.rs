//! Замечания к тексту: замечание сервера или своей проверки, итог проверки; свои проверки
//! (`checks`).

use std::{collections::HashSet, path::PathBuf};

use pepe_core::TextPosition;

pub mod checks;
pub mod fixes;
pub mod marks;

/// Начало имени копии правленого текста рядом с файлом: слежка за диском её пропускает.
pub const COPY_PREFIX: &str = ".pepe-check-";

/// Сколько замечаний берётся из одного уведомления сервера или одного прогона проверки.
pub const PROBLEMS: usize = 10_000;

/// Ошибка или предупреждение сервера или своей проверки в файле: места замечания сервера - в
/// единицах UTF-16, своей проверки - в символах.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub start: TextPosition,
    pub end: TextPosition,
    pub is_error: bool,
    pub message: String,
    /// Код замечания сервера.
    pub code: Option<Code>,
}

/// Код замечания сервера: число или строка.
#[derive(Clone, Debug, PartialEq)]
pub enum Code {
    Number(i32),
    Text(String),
}

impl Problem {
    /// Замечание своей проверки `check` к строке `line` (от нуля): от первого непробельного
    /// символа `from` до конца строки.
    pub fn from_check(check: &str, line: usize, from: usize, message: &str) -> Self {
        Self {
            start: TextPosition { line, column: from },
            end: TextPosition {
                line,
                column: usize::MAX,
            },
            is_error: false,
            message: format!("{check}: {message}"),
            code: None,
        }
    }
}

/// Итог проверки: замечания файлов, у которых они есть, множество всех проверенных файлов,
/// проверка ли это всей области и номер задания.
#[derive(Debug, Default)]
pub struct CheckResults {
    pub found: Vec<(PathBuf, Vec<Problem>)>,
    pub checked: HashSet<PathBuf>,
    pub whole: bool,
    pub generation: u64,
}
