//! Языковые серверы: вопросы и синхронизация текста файлов; запуск и остановка - `lifecycle`,
//! разбор того, что сервер присылает, - `answers`. Сами вопросы о местах, словах и интерфейсах
//! задаёт `code_nav`.

use crate::app::LspEvent;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::{Cursor, Snapshot};
use serde_json::json;

use crate::app::App;
use crate::text::{Text, t};
use crate::{
    lang::syntax::Language,
    lsp::{self, Server},
};

mod answers;
mod lifecycle;
mod sync;

use sync::send_text;

/// Чего редактор ждёт в ответ на запрос.
#[derive(Clone)]
pub(crate) enum PendingRequest {
    /// Ответа на `initialize`: после него сервер готов к вопросам.
    Start,
    /// Мест определения, реализации или использования для файла с этим номером текста,
    /// точка, у которой встанет список мест, и место, о котором спросили.
    Places(PathBuf, u64, Places, Spot, Cursor),
    /// Определения интерфейса, названного в файле: файл и имя интерфейса.
    Parent(PathBuf, String),
    /// Есть ли определение у слова под указателем: файл, номер текста, строка и границы
    /// слова в символах.
    Target(PathBuf, u64, (usize, usize, usize)),
    /// Вариантов дополнения для файла с этим номером текста.
    Complete(PathBuf, u64),
    /// Подсказки о слове под указателем: файл, номер его текста и слово.
    Info(PathBuf, u64, crate::lang::hover::WordSpan),
    /// Семантических токенов файла с этим номером текста.
    Tokens(PathBuf, u64),
    /// Параметров вызова у места курсора файла с этим номером текста.
    Signature(PathBuf, u64, Cursor),
    /// Структуры файла с этим номером текста.
    Symbols(PathBuf, u64),
    /// Действий импорта у места файла с этим номером текста.
    Imports(PathBuf, u64, Cursor),
    /// Правки действия импорта для файла с этим номером текста.
    Resolved(PathBuf, u64),
    /// Подсказок в коде строк файла с этим номером текста.
    Inlays(PathBuf, u64, std::ops::Range<usize>),
}

/// Вопрос серверу: всё о файле и месте на момент вопроса.
pub(crate) struct Question {
    pub(crate) kind: Kind,
    pub(crate) language: Language,
    pub(crate) file: PathBuf,
    pub(crate) revision: u64,
    pub(crate) text: Snapshot,
    /// Строка и позиция в ней в единицах UTF-16, как их ждёт сервер.
    pub(crate) position: (usize, usize),
    /// Место вопроса в символах.
    pub(crate) at: Cursor,
}

impl Question {
    /// Вопрос вида `kind` о месте `at` текста редактора `editor`.
    pub(crate) fn at(
        editor: &pepe_core::Editor,
        language: Language,
        kind: Kind,
        at: Cursor,
    ) -> Self {
        let buffer = editor.buffer();
        let before = buffer.line(at.line, 0..at.column);

        Self {
            kind,
            language,
            file: buffer.path().to_owned(),
            revision: buffer.revision(),
            text: buffer.snapshot(),
            position: (at.line, before.encode_utf16().count()),
            at,
        }
    }
}

/// Запущенный языковой сервер и то, что редактор ему уже сообщил.
pub(crate) struct Service {
    pub(crate) server: Server,
    /// Сервер ответил на `initialize`.
    pub(crate) ready: bool,
    pub(crate) asked: HashMap<u64, PendingRequest>,
    /// Файлы, открытые у сервера: номер текста, который он знает, и номер версии.
    pub(crate) opened: HashMap<PathBuf, (u64, i64)>,
    /// Вопрос, заданный до готовности сервера.
    pub(crate) wanted: Option<Question>,
    pub(crate) indexing: Indexing,
    /// Класс цвета каждого вида семантических токенов сервера; пусто - сервер их не даёт.
    pub(crate) legend: Vec<Option<crate::lang::syntax::Class>>,
    pub(crate) abilities: ServerCapabilities,
    pub(crate) started: Instant,
}

/// Что сервер объявил в ответе на `initialize`, кроме легенды токенов.
#[derive(Default)]
pub(crate) struct ServerCapabilities {
    /// Единицы позиций правок диапазонами; `None` - сервер принимает только весь текст.
    pub(crate) sync: Option<sync::PositionEncoding>,
    /// Знаки, набор которых спрашивает параметры вызова; `None` - сервер их не подсказывает.
    pub(crate) signature: Option<Vec<char>>,
    /// Сервер отдаёт структуру файла (`documentSymbol`).
    pub(crate) symbols: bool,
    /// Сервер отдаёт действия у места (`codeAction`).
    pub(crate) actions: bool,
    /// Сервер отдаёт подсказки в коде (`inlayHint`).
    pub(crate) inlays: bool,
}

impl ServerCapabilities {
    /// Возможности сервера из ответа `message` на `initialize`.
    pub(crate) fn of(message: &serde_json::Value) -> Self {
        let capabilities = message.pointer("/result/capabilities");
        let capabilities = capabilities.unwrap_or(&serde_json::Value::Null);

        let signature = capabilities.get("signatureHelpProvider").map(|provider| {
            let triggers = provider
                .get("triggerCharacters")
                .and_then(|it| it.as_array());
            (triggers.into_iter().flatten())
                .filter_map(|it| it.as_str()?.chars().next())
                .collect()
        });

        let offered = |name: &str| {
            (capabilities.get(name))
                .is_some_and(|provider| provider.as_bool() == Some(true) || provider.is_object())
        };

        Self {
            sync: sync::incremental(capabilities),
            signature,
            symbols: offered("documentSymbolProvider"),
            actions: offered("codeActionProvider"),
            inlays: offered("inlayHintProvider"),
        }
    }
}

/// Сервер, проработавший меньше, после остановки сам не перезапускается: он падает при запуске.
const SHORT_LIFE: Duration = Duration::from_secs(60);
/// Пауза набора, после которой правка уходит языковому серверу.
const TYPING: Duration = Duration::from_millis(300);

/// Работы сервера (индексация проекта) по его уведомлениям `$/progress` и
/// `indexingStarted`/`indexingEnded`.
#[derive(Default)]
pub(crate) struct Indexing {
    /// Сколько работ сервер начал и не закончил.
    working: usize,
    /// Первая работа сервера закончена. Вопросы ждут только её: это быстрый скан классов,
    /// без которого ответ был бы по неполному индексу. Следующая работа PHPantom - полная
    /// индексация ради поиска использований - идёт минутами, и вопросы её не ждут.
    scanned: bool,
}

/// Что уведомление сделало с работами сервера.
#[derive(Debug, PartialEq)]
enum ProgressUpdate {
    /// Работа началась или закончилась.
    Changed,
    /// Ход работы: меняется только доля сделанного.
    Report,
    /// Уведомление не о работе.
    Other,
}

impl Indexing {
    /// Сервер занят работой.
    pub(crate) fn busy(&self) -> bool {
        self.working > 0
    }

    /// Уведомление о ходе работы `progress`; `None` - уведомление не о работе.
    fn note(&mut self, progress: Option<lsp::Progress>) -> ProgressUpdate {
        match progress {
            Some(lsp::Progress::Begin) => self.working += 1,
            Some(lsp::Progress::End) => {
                self.working = self.working.saturating_sub(1);
                self.scanned = true;
            }
            Some(lsp::Progress::Report) => return ProgressUpdate::Report,
            None => return ProgressUpdate::Other,
        }

        ProgressUpdate::Changed
    }
}

impl Service {
    /// Вопросы к серверу пока придержаны: он ещё не закончил первый скан проекта.
    pub(crate) fn scanning(&self) -> bool {
        self.indexing.busy() && !self.indexing.scanned
    }

    /// Забывает ожидаемые ответы, для которых `stale` верно, и просит сервер не отвечать на них.
    pub(crate) fn cancel(&mut self, stale: impl Fn(&PendingRequest) -> bool) {
        let ids: Vec<u64> = (self.asked.iter())
            .filter(|(_, asked)| stale(asked))
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            self.asked.remove(&id);
            self.server.forget(id);
            self.server
                .notify("$/cancelRequest", json!({"id": id}), None);
        }
    }
}

/// Точка редактора, у которой встанет список мест; `None` - у курсора.
pub(crate) type Spot = Option<(f64, f64)>;

/// Какие места кода спрашиваются у сервера.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Places {
    Definition,
    Implementation,
    References,
}

impl Places {
    fn method(self) -> &'static str {
        match self {
            Places::Definition => "textDocument/definition",
            Places::Implementation => "textDocument/implementation",
            Places::References => "textDocument/references",
        }
    }
}

/// Что спрашивают о месте в тексте.
pub(crate) enum Kind {
    /// Мест определения, реализации или использования, точка их списка и место вопроса.
    Places(Places, Spot, Cursor),
    /// Есть ли определение у слова под указателем при зажатом Ctrl: строка и границы слова.
    Target((usize, usize, usize)),
    /// Определения интерфейса, названного в файле: ради знаков у методов класса.
    Parent(String),
    /// Вариантов дополнения.
    Complete,
    /// Подсказки о слове под указателем.
    Info(crate::lang::hover::WordSpan),
    /// Параметров вызова у курсора.
    Signature(crate::lang::signature::Call),
    /// Действий импорта у курсора; замечания сервера у курсора - контекст вопроса.
    Imports(Vec<serde_json::Value>),
}

impl Kind {
    pub(crate) fn method(&self) -> &'static str {
        match self {
            Kind::Places(places, ..) => places.method(),
            Kind::Target(_) | Kind::Parent(_) => "textDocument/definition",
            Kind::Complete => "textDocument/completion",
            Kind::Info(_) => "textDocument/hover",
            Kind::Signature(_) => "textDocument/signatureHelp",
            Kind::Imports(_) => "textDocument/codeAction",
        }
    }
}

impl App {
    /// Сообщает готовому языковому серверу текст вкладки `index`, если он его не знает: в ответ
    /// сервер присылает ошибки файла. Новый файл уходит сразу, правка открытого - после паузы
    /// набора (`Servers::due`), вместе с вопросом о семантических токенах.
    pub(crate) fn sync_server(&mut self, index: usize) {
        let Some(language) = self.language(index) else {
            return;
        };
        let editor = &self.tabs[index];
        let Some(service) = self.lsp.ready(language, false) else {
            return;
        };
        if !editor.buffer().is_supported() {
            return;
        }
        let (file, revision) = (editor.buffer().path(), editor.buffer().revision());
        match service.opened.get(file) {
            Some(&(known, _)) if known == revision => {}
            Some(_) => {
                let file = file.to_owned();
                self.lsp.due.insert(file, Instant::now() + TYPING);
            }
            None => {
                send_text(
                    service,
                    file.to_owned(),
                    language,
                    editor.buffer().snapshot(),
                    None,
                );
                ask_tokens(service, file, revision);
                ask_symbols(service, file, revision);
            }
        }
        self.ask_inlays(index);
    }

    /// Пауза набора в файле `path` кончилась: сервер получает его текст, если ещё не знает,
    /// и вопросы о семантических токенах и подсказках в коде.
    fn send_after_pause(&mut self, path: &Path) {
        let Some(index) = self.tabs.index_of(path) else {
            return;
        };
        let Some(language) = self.language(index) else {
            return;
        };
        let editor = &self.tabs[index];
        let Some(service) = self.lsp.ready(language, false) else {
            return;
        };
        let revision = editor.buffer().revision();
        if service.opened.get(path).map(|&(known, _)| known) != Some(revision) {
            send_text(
                service,
                path.to_owned(),
                language,
                editor.buffer().snapshot(),
                Some(editor.buffer()),
            );
        }
        ask_tokens(service, path, revision);
        ask_symbols(service, path, revision);
        self.ask_inlays(index);
    }

    /// Срабатывают наступившие паузы набора; возвращает ближайший оставшийся срок.
    pub(crate) fn flush_typing_pauses(&mut self, now: Instant) -> Option<Instant> {
        let ripe: Vec<PathBuf> = (self.lsp.due.iter())
            .filter(|&(_, &at)| at <= now)
            .map(|(path, _)| path.clone())
            .collect();
        for path in ripe {
            self.lsp.due.remove(&path);
            self.send_after_pause(&path);
        }

        self.lsp.due.values().min().copied()
    }
}

/// Отправляет готовому серверу отложенный вопрос, когда он закончил первый скан проекта.
pub(crate) fn ask(service: &mut Service) {
    if service.scanning() {
        return;
    }
    if let Some(question) = service.wanted.take() {
        send(service, question, None);
    }
}

/// Спрашивает семантические токены текста `revision` файла `file`; прежний вопрос о них
/// отменяется и у сервера: ответ устарел бы.
fn ask_tokens(service: &mut Service, file: &Path, revision: u64) {
    if service.legend.is_empty() {
        return;
    }
    service.cancel(|asked| matches!(asked, PendingRequest::Tokens(known, _) if known == file));
    let document = json!({"textDocument": {"uri": lsp::uri(file)}});
    let id = (service.server).request("textDocument/semanticTokens/full", document);
    service
        .asked
        .insert(id, PendingRequest::Tokens(file.to_owned(), revision));
}

/// Спрашивает структуру текста `revision` файла `file` (хлебные крошки); прежний вопрос о ней
/// отменяется и у сервера.
fn ask_symbols(service: &mut Service, file: &Path, revision: u64) {
    if !service.abilities.symbols {
        return;
    }
    service.cancel(|asked| matches!(asked, PendingRequest::Symbols(known, _) if known == file));
    let document = json!({"textDocument": {"uri": lsp::uri(file)}});
    let id = (service.server).request("textDocument/documentSymbol", document);
    service
        .asked
        .insert(id, PendingRequest::Symbols(file.to_owned(), revision));
}

/// Отправляет серверу вопрос: сначала текст файла, если сервер его не знает или знает другой;
/// `buffer` - буфер файла, правки которого уходят диапазоном.
pub(crate) fn send(service: &mut Service, question: Question, buffer: Option<&pepe_core::Buffer>) {
    let (address, revision) = (lsp::uri(&question.file), question.revision);
    let known = service.opened.get(&question.file).map(|(known, _)| *known);
    if known != Some(revision) {
        send_text(
            service,
            question.file.clone(),
            question.language,
            question.text,
            buffer,
        );
    }
    let (line, character) = question.position;
    let position = json!({"line": line, "character": character});
    let mut params = json!({"textDocument": {"uri": address}, "position": position});
    // `context` - только у использований (само определение в их список не входит) и у
    // дополнения (вид вызова: 1 - набор).
    match question.kind {
        Kind::Places(Places::References, ..) => {
            params["context"] = json!({"includeDeclaration": false});
        }
        Kind::Complete => params["context"] = json!({"triggerKind": 1}),
        Kind::Signature(ref call) => params["context"] = call.context(),
        Kind::Imports(ref problems) => {
            params = crate::lang::imports::params(&address, question.position, problems);
        }
        _ => {}
    }
    let id = service.server.request(question.kind.method(), params);
    let file = question.file;
    let asked = match question.kind {
        Kind::Places(method, at, from) => PendingRequest::Places(file, revision, method, at, from),
        Kind::Target(word) => PendingRequest::Target(file, revision, word),
        Kind::Parent(interface) => PendingRequest::Parent(file, interface),
        Kind::Complete => PendingRequest::Complete(file, revision),
        Kind::Info(word) => PendingRequest::Info(file, revision, word),
        Kind::Signature(_) => PendingRequest::Signature(file, revision, question.at),
        Kind::Imports(_) => PendingRequest::Imports(file, revision, question.at),
    };
    service.asked.insert(id, asked);
}

/// Языковые серверы: запущенные, готовые и готовящиеся команды, ход индексации, отложенный вопрос.
#[derive(Default)]
pub(crate) struct Servers {
    /// Запущенные языковые серверы по командам запуска и команды языков из настроек.
    services: HashMap<lsp::Program, Service>,
    /// Готовые команды языковых серверов по номерам модулей языков (пустая - сервера у языка
    /// нет) и модули, серверы которых сейчас готовятся.
    provided: HashMap<usize, lsp::Program>,
    providing: HashSet<usize>,
    /// Модули, сервер которых упал сразу после запуска или не подготовился: открытие файла
    /// его не запускает, запускают Ctrl+B, смена команды в настройках и смена проекта.
    deferred_start: HashSet<usize>,
    /// Сколько процентов проекта проиндексировал языковой сервер, если он это сообщает.
    indexed: Option<u64>,
    /// Вопрос о местах, заданный, пока сервер языка готовился: точка списка, место вопроса,
    /// файл и номер его текста.
    deferred_places: Option<(Places, Spot, Cursor, (PathBuf, u64))>,
    /// Файлы с правкой, которая уйдёт серверу после паузы набора, и срок паузы.
    due: HashMap<PathBuf, Instant>,
}

impl Servers {
    /// Запущенный сервер языка `language`.
    pub(crate) fn of(&mut self, language: Language) -> Option<&mut Service> {
        let command = self.provided.get(&language.module())?;

        self.services.get_mut(command)
    }

    /// Запущенный сервер языка `language`, готовый к вопросам; `scan` - и закончивший первый
    /// скан проекта.
    pub(crate) fn ready(&mut self, language: Language, scan: bool) -> Option<&mut Service> {
        (self.of(language)).filter(|service| service.ready && !(scan && service.scanning()))
    }

    /// Команда сервера модуля `module`, найденная или поставленная; пустая - сервера нет.
    pub(crate) fn server_command(&self, module: usize) -> Option<&lsp::Program> {
        self.provided.get(&module)
    }

    /// Готовый сервер языка `language` отдаёт структуру файла: у его вкладок хлебные крошки.
    pub(crate) fn provides_symbols(&self, language: Language) -> bool {
        let command = self.provided.get(&language.module());
        let service = command.and_then(|command| self.services.get(command));

        service.is_some_and(|service| service.ready && service.abilities.symbols)
    }

    /// Команда готового сервера модуля `module`.
    pub(crate) fn ready_command(&self, module: usize) -> Option<&lsp::Program> {
        (self.provided.get(&module))
            .filter(|command| (self.services.get(*command)).is_some_and(|it| it.ready))
    }

    /// Проценты индексации проекта сервером.
    pub(crate) fn indexed(&self) -> Option<u64> {
        self.indexed
    }

    /// Сервер модуля `module` больше не придержан: его можно готовить и запускать.
    pub(crate) fn allow_start(&mut self, module: usize) {
        self.deferred_start.remove(&module);
    }

    /// Вопрос о местах ждёт, пока сервер найдётся или поставится.
    pub(crate) fn defer_places(&mut self, wish: (Places, Spot, Cursor, (PathBuf, u64))) {
        self.deferred_places = Some(wish);
    }

    /// Вопрос о местах `question` - серверу `command`, прежние такие вопросы всех серверов
    /// отменяются; готовый сервер получает его сразу.
    pub(crate) fn want(&mut self, command: &lsp::Program, question: Question) {
        for service in self.services.values_mut() {
            service.wanted = None;
        }
        let Some(service) = self.services.get_mut(command) else {
            return;
        };
        service.wanted = Some(question);
        if service.ready {
            ask(service);
        }
    }

    /// Команды серверов в настройках сменились с `before` на `after`: модули со сменённой
    /// командой готовят её заново.
    pub(crate) fn commands_changed(&mut self, before: &[String], after: &[String]) {
        (self.provided).retain(|&module, _| before[module] == after[module]);
        (self.deferred_start).retain(|&module| before[module] == after[module]);
    }

    /// Подпись состояния языка `module` на экране настроек; `on` - язык включён.
    pub(crate) fn language_state(&self, module: usize, on: bool) -> &'static str {
        match (on, self.provided.get(&module)) {
            (false, _) => t(Text::LanguageOff),
            _ if !crate::lsp::has_server(module) => "",
            _ if self.providing.contains(&module) => t(Text::PreparingServer),
            (_, Some(command)) if command.is_empty() => t(Text::HighlightOnlyState),
            (_, Some(command)) if self.services.contains_key(command) => t(Text::ServerRunning),
            _ => t(Text::ServerWithFirstFile),
        }
    }

    #[cfg(test)]
    pub(crate) fn provide(&mut self, module: usize, command: lsp::Program) {
        self.provided.insert(module, command);
    }

    #[cfg(test)]
    pub(crate) fn add_service(&mut self, command: lsp::Program, service: Service) {
        self.services.insert(command, service);
    }

    #[cfg(test)]
    pub(crate) fn service(&self, command: &lsp::Program) -> Option<&Service> {
        self.services.get(command)
    }

    #[cfg(test)]
    pub(crate) fn asking(&self) -> bool {
        (self.services.values()).any(|service| !service.asked.is_empty())
    }

    #[cfg(test)]
    pub(crate) fn set_indexed(&mut self, indexed: Option<u64>) {
        self.indexed = indexed;
    }
}

impl crate::lsp::language_servers::Servers {
    /// Забывает ожидаемые ответы, для которых `stale` верно, у всех серверов и просит серверы
    /// не отвечать на них.
    pub(crate) fn cancel(&mut self, stale: impl Fn(&PendingRequest) -> bool) {
        for service in self.services.values_mut() {
            service.cancel(&stale);
        }
    }
}

impl App {
    /// Событие языковых серверов: команда готова, ответ, сервер завершился.
    pub(crate) fn on_lsp(&mut self, event: LspEvent) {
        match event {
            LspEvent::CommandReady(module, command) => self.provided(module, command),
            LspEvent::Reply(id, message) => self.server_replied(id, message),
            LspEvent::Stopped(id) => self.stopped(id),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Готовый сервер PHP-заглушка (`sleep`) с возможностями `abilities`: вопросы к нему
    /// остаются ждущими. Возвращает его команду.
    pub(crate) fn serving(app: &mut App, abilities: ServerCapabilities) -> lsp::Program {
        let dir = crate::infra::util::TempDir::new("serving");
        let proxy = (app.proxy).map(|(id, message)| match message {
            Some(message) => crate::app::Event::Lsp(LspEvent::Reply(id, message)),
            None => crate::app::Event::Lsp(LspEvent::Stopped(id)),
        });
        let command: lsp::Program = vec!["sleep".into(), "30".into()];
        let server = Server::start(&command, &dir, proxy).unwrap();
        let service = Service {
            server,
            ready: true,
            asked: HashMap::new(),
            opened: HashMap::new(),
            wanted: None,
            indexing: Indexing::default(),
            legend: Vec::new(),
            abilities,
            started: Instant::now(),
        };
        app.lsp.provide(Language::Php.module(), command.clone());
        app.lsp.add_service(command.clone(), service);

        command
    }

    #[test]
    fn language_row_tells_what_its_server_is_doing() {
        let php = Language::Php.module();
        let mut lsp = Servers::default();
        assert_eq!(lsp.language_state(php, false), "выключен");
        assert_eq!(lsp.language_state(php, true), "сервер - с первым файлом");
        lsp.providing.insert(php);
        assert_eq!(lsp.language_state(php, true), "готовлю сервер…");
        lsp.providing.clear();
        lsp.provided.insert(php, Vec::new());
        assert_eq!(lsp.language_state(php, true), "только подсветка");
        let markdown = Language::Markdown.module();
        assert_eq!(lsp.language_state(markdown, true), "");
    }

    #[test]
    fn abilities_are_read_from_the_initialize_answer() {
        let answer = json!({"result": {"capabilities": {
            "signatureHelpProvider": {"triggerCharacters": ["(", ","]},
            "documentSymbolProvider": {"label": "x"},
        }}});
        let abilities = ServerCapabilities::of(&answer);
        assert_eq!(abilities.signature, Some(vec!['(', ',']));
        assert!(abilities.symbols && abilities.sync.is_none());
        let bare = ServerCapabilities::of(&json!({"result": {"capabilities": {
            "documentSymbolProvider": false,
        }}}));
        assert!(bare.signature.is_none() && !bare.symbols);
    }

    #[test]
    fn edit_reaches_the_server_after_the_typing_pause() {
        let (mut app, _events) = crate::app::tests::with_tab("typed.php", "<?php\n");
        let (typed, other) = (PathBuf::from("/p/typed.php"), PathBuf::from("/p/other.php"));
        let now = Instant::now();
        app.lsp.due.insert(typed.clone(), now);
        app.lsp.due.insert(other.clone(), now + TYPING);
        assert_eq!(app.flush_typing_pauses(now), Some(now + TYPING));
        assert!(!app.lsp.due.contains_key(&typed) && app.lsp.due.contains_key(&other));
        assert_eq!(app.flush_typing_pauses(now + TYPING), None);
        assert!(app.lsp.due.is_empty());
    }
}
