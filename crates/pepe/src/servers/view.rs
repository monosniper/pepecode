//! Виды серверов языка: замечания, состояние серверов, структура файлов.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_core::{Snapshot, TextPosition};
use pepe_lib::{diag::Problem, lsp::Program};

use crate::{
    exec::{SinglePublisher, ViewReader, ViewType, work::SubscriptionId},
    system::FileStructure,
};

/// Сколько просьба, которая ждала запуска сервера, ждёт от готового начала чтения проекта: он сообщает
/// о нём уже после готовности, а до конца чтения ответил бы "ничего нет".
pub(crate) const FIRST_WORK_DELAY: Duration = Duration::from_millis(500);

/// Через сколько после последней потери событий серверы запускаются заново: теряются они, пока
/// меняются тысячи файлов, и потери идут подряд.
pub(crate) const LOST_EVENTS_DELAY: Duration = Duration::from_secs(3);

/// Пауза набора, после которой правка уходит серверу.
pub(crate) const TYPING_DELAY: Duration = Duration::from_millis(300);

/// За сколько сервер прочтёт отправленный текст. Пока это время не прошло, пустой ответ может быть
/// преждевременным.
pub(crate) const TEXT_READ_TIME: Duration = Duration::from_secs(2);

/// Замечания одного сервера и их места в нынешнем тексте. Сами замечания не меняются, поэтому у
/// копий вида они общие.
#[derive(Clone, Debug)]
pub struct ServerProblems {
    /// Начало, конец и номер замечания в `problems`.
    pub(super) ranges: Vec<(TextPosition, TextPosition, usize)>,
    pub(super) problems: Arc<[Problem]>,
}

/// Списки замечаний сравниваются по указателю, а не по содержимому.
impl PartialEq for ServerProblems {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.problems, &other.problems) && self.ranges == other.ranges
    }
}

/// Замечания серверов к файлу; у открытого файла их места сдвигаются за правками. Позиции в
/// строке - в единицах UTF-16; `start` и `end` самого замечания остаются местами присланного
/// текста.
#[derive(Clone, Debug)]
pub struct ProblemsView {
    pub(super) server_problems: Vec<ServerProblems>,
    /// Открытый текст, к которому относятся места; у закрытого файла - `None`.
    pub(super) text: Option<Snapshot>,
}

/// Тексты сравниваются по ревизии.
impl PartialEq for ProblemsView {
    fn eq(&self, other: &Self) -> bool {
        let revision = |view: &Self| view.text.as_ref().map(Snapshot::revision);

        self.server_problems == other.server_problems && revision(self) == revision(other)
    }
}

impl ProblemsView {
    /// Открытый текст, к которому относятся места замечаний.
    pub fn text(&self) -> Option<&Snapshot> {
        self.text.as_ref()
    }

    /// Начало, конец и замечание.
    pub fn iter(&self) -> impl Iterator<Item = (TextPosition, TextPosition, &Problem)> {
        self.server_problems.iter().flat_map(|server| {
            let ranges = server.ranges.iter();

            ranges.map(|&(start, end, index)| (start, end, &server.problems[index]))
        })
    }
}

pub struct Problems;

impl ViewType for Problems {
    type Publisher = SinglePublisher<super::Servers>;
    type Id = PathBuf;
    type Value = ProblemsView;
}

/// Состояние сервера модуля языка; если вида нет, сервер запустится с первым файлом.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ServerState {
    /// Запустится с первым файлом или по просьбе.
    Waits,
    /// Команда сервера ищется или устанавливается.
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
    /// Готовый сервер форматирует часть файла; о неготовом считается, что да.
    pub formats_ranges: bool,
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
#[derive(Clone, Debug, PartialEq)]
pub struct ServerActivityView {
    /// Чей это ход: подписка на процесс.
    pub process: SubscriptionId,
    pub is_ready: bool,
    pub symbols: bool,
    pub formats_ranges: bool,
    /// Сервер ищет символы по всему проекту.
    pub project_symbols: bool,
    /// С какого времени сервер занят и читает ли он проект впервые.
    pub busy: Option<(Instant, bool)>,
    /// Доля сделанного в процентах, если сервер её назвал.
    pub percent: Option<u64>,
    /// Идущие работы, как их назвал сервер, - для журнала; только в режиме отладки.
    pub works: Option<Arc<str>>,
}

/// Процесс сервера по его команде: у модулей с одной командой процесс общий.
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
    pub file_structure: FileStructure,
}

impl PartialEq for OutlineView {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision && {
            Arc::ptr_eq(&self.file_structure.symbols, &other.file_structure.symbols)
        }
    }
}

/// Структура открытого файла; её запрашивают после каждой отправки текста серверу.
pub struct Outline;

impl ViewType for Outline {
    type Publisher = SinglePublisher<super::Servers>;
    type Id = PathBuf;
    type Value = OutlineView;
}

/// Серверы, которые ищут символы по всему проекту.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SymbolServers {
    /// Команды серверов, которые готовы искать.
    pub ready_programs: Vec<Program>,
    /// Какой-то сервер ещё готовится или впервые читает проект.
    pub is_preparing: bool,
    /// Запущен хотя бы один сервер.
    pub is_running: bool,
}

/// Кого можно спросить о символах проекта.
pub fn symbol_servers(views: &ViewReader) -> SymbolServers {
    let mut servers = SymbolServers::default();
    for command in views.ids::<ServerActivity>() {
        let Some(activity) = views.read::<ServerActivity>(command) else {
            continue;
        };
        servers.is_running = true;
        let is_indexing = activity
            .busy
            .is_some_and(|(_, is_first_scan)| is_first_scan);
        match (activity.is_ready, activity.project_symbols) {
            (true, false) => {}
            (true, true) if !is_indexing => servers.ready_programs.push(command.clone()),
            _ => servers.is_preparing = true,
        }
    }
    let mut modules = views
        .ids::<LanguageServer>()
        .filter_map(|module| views.read::<LanguageServer>(module));
    servers.is_preparing |= modules.any(|server| server.state == ServerState::Preparing);

    servers
}
