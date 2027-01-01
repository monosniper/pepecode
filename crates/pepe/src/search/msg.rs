use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{TextPosition, visible_path};
use pepe_lib::{infra::failure::Failure, lsp::Program, search::directories::ProjectDirectories};

use crate::{
    exec::{Reply, view::OpenCause, work::Answer},
    highlighting::msg::FileLineColors,
    popup::msg::PopupAnswer,
    search::view::RecentScopesView,
    servers::msg::ServerResponse,
    system::{ClipboardRead, ProjectMatches, Replacement},
};

/// Вхождение: номер строки, первый символ и символ за последним.
pub type SearchMatch = (usize, usize, usize);

/// Пути файлов от корня проекта, какими их показывают и сравнивают с набранным.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListedNames {
    names: Vec<String>,
    /// Настоящие пути тех, в чьём имени записаны особые знаки: показанное имя ведёт в никуда.
    unprintable: BTreeMap<String, PathBuf>,
}

impl ListedNames {
    pub(super) fn new(paths: Vec<PathBuf>) -> Self {
        let mut unprintable = BTreeMap::new();
        let names = paths.into_iter().map(|path| {
            let name = visible_path(&path);
            let is_printable = name.escapes.is_empty();
            let name = name.into_text();
            if !is_printable {
                unprintable.insert(name.clone(), path);
            }

            name
        });

        ListedNames {
            names: names.collect(),
            unprintable,
        }
    }

    pub(super) fn shown(&self) -> &[String] {
        &self.names
    }

    pub(super) fn count(&self) -> usize {
        self.names.len()
    }

    /// Путь файла, показанного как `name`.
    pub(super) fn path<'a>(&'a self, name: &'a str) -> &'a Path {
        self.unprintable
            .get(name)
            .map_or(Path::new(name), |path| path)
    }
}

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
        start: GrepStart,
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
        answer: Answer<Result<(ListedNames, bool), Failure>>,
    },
    /// Пришли директории проекта `root`, в которых есть файлы для поиска.
    DirectoriesListed {
        root: PathBuf,
        /// Директории и обрезан ли список файлов, по которому они собраны.
        answer: Answer<Result<(Arc<ProjectDirectories>, bool), Failure>>,
    },
    /// Узнали, есть ли в проекте набранная директория.
    DirectoryChecked {
        directory: PathBuf,
        answer: Answer<bool>,
    },
    /// Недавние маски и директории из прочитанного сеанса.
    RestoreRecentScopes(RecentScopesView),
    /// Пришли файлы, подходящие под набранное, лучшие первыми.
    Ranked(Answer<Vec<String>>),
    ProjectMatches(Answer<ProjectMatches>),
    /// Ответ на вопрос, менять ли и то, чего в обрезанном списке нет.
    ReplaceConfirmed(Reply<PopupAnswer>),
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
    Planned(Answer<Result<ReplacePlan, Failure>>),
    /// Прочитан буфер обмена для строки поиска с этим номером.
    Pasted {
        number: u64,
        field: usize,
        clipboard: ClipboardRead,
    },
}

/// Где искать, когда окошко поиска по проекту открывается.
#[derive(Clone, Debug, PartialEq)]
pub enum GrepStart {
    /// Там же, где в прошлый раз.
    Remembered,
    WholeProject,
    /// В директории с вложенными; путь - от корня проекта.
    Directory(PathBuf),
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
