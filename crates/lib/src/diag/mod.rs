//! Замечания к тексту от языкового сервера и от своих проверок, итог проверки; сами проверки
//! запускает `checks`.

use std::{collections::HashSet, path::PathBuf};

use pepe_core::TextPosition;

pub mod checks;
pub mod fixes;
pub mod marks;

/// Начало имени копии, по которой проверяется файл с несохранёнными правками. Слежка за диском
/// такие файлы пропускает.
pub const COPY_PREFIX: &str = ".pepe-check-";

/// Сколько замечаний читается из одного уведомления сервера или одного прогона проверки.
pub const PROBLEMS: usize = 10_000;

/// Ошибка или предупреждение в файле от сервера или своей проверки. Позиции сервера - в единицах
/// UTF-16, своей проверки - в символах.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub start: TextPosition,
    pub end: TextPosition,
    pub is_error: bool,
    pub message: String,
    pub code: Option<Code>,
}

/// Код замечания сервера: число или строка.
#[derive(Clone, Debug, PartialEq)]
pub enum Code {
    Number(i32),
    Text(String),
}

impl Problem {
    /// Замечание своей проверки `check` к строке `line` (от нуля). Начинается с первого
    /// непробельного символа, то есть после отступа `indent`, и идёт до конца строки.
    pub fn from_check(check: &str, line: usize, indent: usize, message: &str) -> Self {
        Self {
            start: TextPosition {
                line,
                column: indent,
            },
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

/// Итог проверки: файлы с замечаниями, все проверенные файлы, признак проверки всей области и номер
/// задания.
#[derive(Debug, Default)]
pub struct CheckResults {
    pub found: Vec<(PathBuf, Vec<Problem>)>,
    pub checked: HashSet<PathBuf>,
    pub whole: bool,
    pub generation: u64,
}
