//! Сообщения `Diag`: замечания серверов, итог своих проверок, быстрые исправления, нажатие по
//! отметке строки, указатель над текстом; замечание и итог проверки.

use std::{collections::HashSet, path::PathBuf};

use pepe_core::Cursor;

use crate::app::ask::{Message, Ticket};

/// Сообщение замечаниям.
#[derive(Debug)]
pub(crate) enum DiagMsg {
    /// Замечания сервера с номером запуска `server` о файле `file` (пустые - замечаний нет).
    Diagnosed {
        server: u64,
        file: PathBuf,
        problems: Vec<Problem>,
    },
    /// Сервер с номером запуска `id` остановлен: его замечания забыты.
    ServerGone { id: u64 },
    /// Итог своих проверок; упавший поток - пустой итог.
    Checked(CheckResults),
    /// Быстрые исправления у курсора (Alt+Enter).
    OfferFixes,
    /// Нажатие по отметке строки `line`: курсор к её первому замечанию.
    MarkClick(usize),
    /// Указатель двинулся: место текста под ним (`pointed`, по карте прошлого кадра),
    /// `over_text` - над свободной зоной текста, `marked` - подсказка отметки строки под ним и
    /// ошибка ли в ней, `at` - точка области.
    Pointer {
        pointed: Option<Cursor>,
        over_text: bool,
        marked: Option<(String, bool)>,
        at: (f64, f64),
    },
    /// Старый путь до `Fact::Moved` (Т6б): файл ушёл с пути `from`.
    Moved(PathBuf),
    /// Старый путь до `Fact::DiskChanged` (Т5): чужие перемены файлов `foreign`; `scope` - могла
    /// смениться область проверок (появился или пропал файл, индекс git, потеря событий).
    DiskChanged { foreign: Vec<PathBuf>, scope: bool },
    /// Ответы серверов и меню исправлений.
    Answered(Ticket, crate::app::Answer),
}

impl Message for DiagMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(DiagMsg::Answered(ticket, answer))
    }
}

/// Начало имени копии правленого текста рядом с файлом: слежка за диском её пропускает.
pub(crate) const COPY: &str = ".pepe-check-";

/// Сколько замечаний берётся из одного уведомления сервера или одного прогона проверки.
pub(crate) const PROBLEMS: usize = 10_000;

/// Ошибка или предупреждение сервера или своей проверки в файле: места замечания сервера - в
/// единицах UTF-16, своей проверки - в символах.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Problem {
    pub(crate) start: Cursor,
    pub(crate) end: Cursor,
    pub(crate) error: bool,
    pub(crate) message: String,
    /// Код замечания сервера.
    pub(crate) code: Option<Code>,
}

/// Код замечания сервера: число или строка.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Code {
    Number(i32),
    Text(String),
}

impl Problem {
    /// Замечание своей проверки `check` к строке `line` (от нуля): от первого непробельного
    /// знака `from` до конца строки.
    pub(crate) fn noted(check: &str, line: usize, from: usize, message: &str) -> Self {
        Self {
            start: Cursor { line, column: from },
            end: Cursor {
                line,
                column: usize::MAX,
            },
            error: false,
            message: format!("{check}: {message}"),
            code: None,
        }
    }
}

/// Итог проверки: замечания файлов, у которых они есть, множество всех проверенных файлов,
/// проверка ли это всей области и номер задания.
#[derive(Debug, Default)]
pub(crate) struct CheckResults {
    pub(crate) found: Vec<(PathBuf, Vec<Problem>)>,
    pub(crate) checked: HashSet<PathBuf>,
    pub(crate) whole: bool,
    pub(crate) generation: u64,
}
