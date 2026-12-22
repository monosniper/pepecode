//! Опубликованное серверов языка.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use lsp_types::DocumentSymbolResponse;
use pepe_core::{Snapshot, TextPosition};
use pepe_lib::{diag::Problem, hints::breadcrumbs::Symbol, lsp::Program};

use crate::exec::{SinglePublisher, ViewType};

/// Пауза набора, после которой правка уходит серверу.
pub(crate) const TYPING_DELAY: Duration = Duration::from_millis(300);

/// Замечания одного сервера: места нынешнего текста рядом с общими замечаниями.
#[derive(Clone, Debug)]
pub struct ServerProblems {
    /// Начало, конец и номер замечания.
    pub(super) ranges: Vec<(TextPosition, TextPosition, usize)>,
    pub(super) problems: Arc<[Problem]>,
}

/// Сами замечания сравниваются по куску, а не по содержимому.
impl PartialEq for ServerProblems {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.problems, &other.problems) && self.ranges == other.ranges
    }
}

/// Замечания серверов к файлу, открытому или нет: у открытого места сдвигаются за правками.
/// Позиции в строке - в единицах UTF-16; `start` и `end` самого замечания - места присланного
/// текста.
#[derive(Clone, Debug)]
pub struct ProblemsView {
    pub(super) server_problems: Vec<ServerProblems>,
    /// Открытый текст, к которому места; у закрытого файла - нет.
    pub(super) text: Option<Snapshot>,
}

/// Текст сравнивается по ревизии.
impl PartialEq for ProblemsView {
    fn eq(&self, other: &Self) -> bool {
        let revision = |view: &Self| view.text.as_ref().map(Snapshot::revision);

        self.server_problems == other.server_problems && revision(self) == revision(other)
    }
}

impl ProblemsView {
    /// Открытый текст, к которому места замечаний.
    pub fn text(&self) -> Option<&Snapshot> {
        self.text.as_ref()
    }

    /// Начало, конец и замечание.
    pub fn iter(&self) -> impl Iterator<Item = (TextPosition, TextPosition, &Problem)> {
        self.server_problems.iter().flat_map(|noted| {
            let spots = noted.ranges.iter();

            spots.map(|&(start, end, at)| (start, end, &noted.problems[at]))
        })
    }
}

pub struct Problems;

impl ViewType for Problems {
    type Publisher = SinglePublisher<super::Servers>;
    type Id = PathBuf;
    type Value = ProblemsView;
}

/// Что с сервером модуля языка; вида нет - сервер поднимется с первым файлом.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ServerState {
    /// Поднимется с первым файлом или по просьбе.
    Waits,
    /// Находится или ставится.
    Preparing,
    /// Сервера нет: только подсветка.
    Absent,
    /// Процесс запущен.
    Running,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LanguageServerView {
    pub state: ServerState,
    /// Имя сервера, который готов к вопросам.
    pub name: Option<String>,
    /// Готовый сервер отдаёт структуру файлов.
    pub symbols: bool,
    /// Сервер готов и прочёл проект: отвечает и на вопросы обо всём проекте.
    pub project_indexed: bool,
}

/// Сервер модуля языка по номеру модуля.
pub struct LanguageServer;

impl ViewType for LanguageServer {
    type Publisher = SinglePublisher<super::Servers>;
    type Id = usize;
    type Value = LanguageServerView;
}

/// Чем занят процесс сервера.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ServerActivityView {
    pub ready: bool,
    pub symbols: bool,
    /// С какого времени идут его работы и первая ли это - чтение проекта.
    pub busy: Option<(Instant, bool)>,
    /// Доля сделанного в процентах, если сервер её назвал.
    pub percent: Option<u64>,
}

/// Процесс сервера по его команде: модули с одной командой делят один.
pub struct ServerActivity;

impl ViewType for ServerActivity {
    type Publisher = SinglePublisher<super::Servers>;
    type Id = Program;
    type Value = ServerActivityView;
}

/// Структура текста `revision`.
#[derive(Clone, Debug)]
pub struct OutlineView {
    pub revision: u64,
    pub symbols: Arc<DocumentSymbolResponse>,
    /// Оно же плоским списком, места - в символах текста, каким он был при ответе.
    pub found: Arc<Vec<Symbol>>,
}

impl PartialEq for OutlineView {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision && Arc::ptr_eq(&self.symbols, &other.symbols)
    }
}

/// Структура открытого файла: спрашивается о каждом тексте, который сервер узнал после паузы
/// набора.
pub struct Outline;

impl ViewType for Outline {
    type Publisher = SinglePublisher<super::Servers>;
    type Id = PathBuf;
    type Value = OutlineView;
}
