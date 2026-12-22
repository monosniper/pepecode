use std::{path::PathBuf, sync::Arc};

use pepe_core::TextPosition;

use crate::{
    exec::{Reply, view::OpenCause, work::Answer},
    highlighting::msg::FileLineColors,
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
    /// Закрыть строку поиска, где бы ни был фокус.
    Cancel,
    /// Перейти к следующему или прошлому (`back`) вхождению.
    Step {
        back: bool,
    },
    /// Пришли вхождения в тексте ревизии `revision`.
    Found {
        revision: u64,
        then: AfterSearch,
        answer: Answer<Vec<SearchMatch>>,
    },
    /// Замена отдана тексту ревизии `revision`; `all` - сколько мест, если заменялись все.
    Replaced {
        revision: u64,
        all: Option<usize>,
    },
    /// Пришли пути файлов проекта `root` от него и признак, что список обрезан.
    FilesListed {
        root: PathBuf,
        answer: Answer<(Vec<String>, bool)>,
    },
    /// Пришли файлы, подходящие под набранное, лучшие первыми.
    Ranked(Answer<Vec<String>>),
    ProjectMatches(Answer<ProjectMatches>),
    /// Пришли цвета файла, в котором есть найденные строки.
    ColorsReceived {
        path: PathBuf,
        reply: Reply<FileLineColors>,
    },
    /// Готов план замены по проекту.
    Planned(Answer<ReplacePlan>),
    /// Прочитан буфер обмена для строки поиска с этим номером.
    Pasted(u64, ClipboardRead),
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
}

/// Правки текста `revision` файла `path`.
#[derive(Debug)]
pub struct TextReplacements {
    pub path: PathBuf,
    pub revision: u64,
    pub replacements: Vec<(TextPosition, TextPosition, String)>,
}
