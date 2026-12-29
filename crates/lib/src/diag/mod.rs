//! Замечания к тексту от языкового сервера и от своих проверок, итог проверки; сами проверки
//! запускает `checks`.

use std::{collections::HashSet, path::PathBuf, sync::Arc};

use crate::infra::failure::Failure;

use lsp_types::Diagnostic;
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
    /// Замечание сервера в том виде, в котором он его прислал: с кодом, источником и своими
    /// данными. По ним он ищет исправления.
    pub diagnostic: Option<Arc<Diagnostic>>,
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
            diagnostic: None,
        }
    }
}

/// Замечание своей проверки `check`.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckProblem {
    pub check: String,
    pub problem: Problem,
}

/// Чем кончились запуски проверки `check` по файлам одного задания.
#[derive(Debug)]
pub struct CheckRun {
    pub check: String,
    /// Почему проверка не выполнена; `None` - выполнена по всем файлам.
    pub failure: Option<Failure>,
    /// Файлы, о которых проверка из-за сбоя ничего не сказала.
    pub unchecked: HashSet<PathBuf>,
}

/// Итог проверки: файлы с замечаниями, все файлы задания, запуски каждой проверки, признак проверки
/// всей области и номер задания.
#[derive(Debug, Default)]
pub struct CheckResults {
    pub problems_by_file: Vec<(PathBuf, Vec<CheckProblem>)>,
    pub checked_files: HashSet<PathBuf>,
    pub runs: Vec<CheckRun>,
    pub is_full_scope: bool,
    pub generation: u64,
}
