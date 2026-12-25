use std::{path::PathBuf, sync::Arc};

use pepe_core::TextPosition;
use pepe_lib::lsp::Program;

use crate::{
    exec::{Reply, view::OpenCause, work::Answer},
    highlighting::msg::FileLineColors,
    servers::msg::ServerResponse,
    system::{ClipboardRead, ProjectMatches, Replacement},
};

/// Вхождение: номер строки, первый символ и символ за последним.
pub type SearchMatch = (usize, usize, usize);

#[derive(Debug)]
pub enum SearchMsg {
    /// Открыть строку поиска в тексте; `replace` - с полем замены.
    Find {
        cause: OpenCause,
        replace: bool,
    },
    /// Открыть окошко поиска по проекту.
    Grep {
        cause: OpenCause,
        replace: bool,
    },
    /// Открыть окошко поиска файла, а открытое закрыть.
    File(OpenCause),
    /// Открыть окошко поиска символа по проекту, а открытое закрыть.
    Symbol(OpenCause),
    /// Открыть окошко символов файла активной панели, а открытое закрыть.
    FileSymbol(OpenCause),
    /// Закрыть строку поиска, где бы ни был фокус.
    Cancel,
    /// Перейти к следующему или прошлому (`back`) вхождению.
    Step {
        back: bool,
    },
    /// Пришли вхождения в тексте ревизии `revision`.
    Found {
        revision: u64,
        after_search: AfterSearch,
        answer: Answer<Vec<SearchMatch>>,
    },
    /// Замена отдана тексту ревизии `revision`; `all` - сколько мест, если заменялись все.
    Replaced {
        revision: u64,
        all: Option<usize>,
    },
    /// Пришли пути файлов проекта `root` от него и признак, что список обрезан. Ошибка - git не
    /// ответил.
    FilesListed {
        root: PathBuf,
        answer: Answer<Result<(Vec<String>, bool), String>>,
    },
    /// Пришли файлы, подходящие под набранное, лучшие первыми.
    Ranked(Answer<Vec<String>>),
    ProjectMatches(Answer<ProjectMatches>),
    /// Сервер с этой командой ответил о символах проекта.
    SymbolsFound(Program, Reply<ServerResponse>),
    /// Имя выбранного символа найдено в его файле.
    SymbolLocated(Answer<SymbolTarget>),
    /// Пришли цвета файла, в котором есть найденные строки.
    ColorsReceived {
        path: PathBuf,
        reply: Reply<FileLineColors>,
    },
    /// Готов план замены по проекту.
    Planned(Answer<Result<ReplacePlan, String>>),
    /// Прочитан буфер обмена для строки поиска с этим номером.
    Pasted(u64, ClipboardRead),
}

/// Куда перейти к символу: файл, место имени со столбцом в единицах UTF-16 и открыть ли файл в
/// соседней панели. Без места файл открывается там, где его закрыли.
#[derive(Debug)]
pub struct SymbolTarget {
    pub path: PathBuf,
    pub at: Option<TextPosition>,
    pub is_aside: bool,
}

/// Что сделать, когда вхождения найдены.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AfterSearch {
    /// Выделить ближайшее.
    Select,
    /// Оставить выделение.
    KeepSelection,
    /// Выделить ближайшее и сообщить, сколько мест заменено.
    ReportReplaced(usize),
}

/// План замены по проекту: файлы на диске и правки открытых текстов.
#[derive(Debug)]
pub struct ReplacePlan {
    pub files: Vec<PathBuf>,
    pub texts: Vec<TextReplacements>,
    pub swap: Arc<Replacement>,
    /// Файлов в проекте больше предела обхода: в остальные план не заглядывал.
    pub is_truncated: bool,
}

/// Правки текста `revision` файла `path`.
#[derive(Debug)]
pub struct TextReplacements {
    pub path: PathBuf,
    pub revision: u64,
    pub replacements: Vec<(TextPosition, TextPosition, String)>,
}
