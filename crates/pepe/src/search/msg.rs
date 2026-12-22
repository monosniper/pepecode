use std::{path::PathBuf, sync::Arc};

use pepe_core::TextPosition;

use crate::{
    exec::{Reply, view::OpenCause, work::Answer},
    highlighting::msg::FileLineColors,
    system::{ClipboardRead, ProjectMatches, Replacement},
};

/// Вхождение: строка, первый символ и символ за последним.
pub type SearchMatch = (usize, usize, usize);

#[derive(Debug)]
pub enum SearchMsg {
    /// Строка поиска в тексте, `replace` - с полем замены; открытая открывается заново.
    Find {
        cause: OpenCause,
        replace: bool,
    },
    /// Окошко поиска по проекту.
    Grep {
        cause: OpenCause,
        replace: bool,
    },
    /// Окошко поиска файла; открытое закрывается.
    File(OpenCause),
    /// Закрыть открытую строку, у кого бы ни были клавиши.
    Cancel,
    /// К следующему или прошлому (`back`) вхождению.
    Step {
        back: bool,
    },
    /// Вхождения в тексте `revision`.
    Found {
        revision: u64,
        then: AfterSearch,
        answer: Answer<Vec<SearchMatch>>,
    },
    /// Замена в тексте `revision` отдана ему; `all` - сколько мест, если заменялись все.
    Replaced {
        revision: u64,
        all: Option<usize>,
    },
    /// Файлы проекта `root`, пути от него, и обрезан ли обход.
    FilesListed {
        root: PathBuf,
        answer: Answer<(Vec<String>, bool)>,
    },
    /// Файлы, подходящие под набранное, лучшие первыми.
    Ranked(Answer<Vec<String>>),
    ProjectMatches(Answer<ProjectMatches>),
    /// Цвета файла найденных строк.
    ColorsReceived {
        path: PathBuf,
        reply: Reply<FileLineColors>,
    },
    /// Что менять по проекту.
    Planned(Answer<ReplacePlan>),
    /// Буфер обмена прочитан для строки с этим номером.
    Pasted(u64, ClipboardRead),
}

/// Что сделать, когда вхождения найдены.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AfterSearch {
    /// Выделить ближайшее.
    Select,
    /// Оставить выделение.
    KeepSelection,
    /// Выделить ближайшее и сказать, сколько мест заменено.
    ReportReplaced(usize),
}

/// Замена по проекту: файлы на диске и правки открытых текстов.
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
