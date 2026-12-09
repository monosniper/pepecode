//! Языковые серверы: запуск и остановка, синхронизация текста файлов и разбор того, что
//! сервер присылает. Сами вопросы о местах, словах и интерфейсах задаёт `code_nav`.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::{Cursor, Snapshot};
use serde_json::{Value, json};

use crate::text::{Phrase, Text, t};
use crate::{
    app::{App, Event},
    chrome::status::Work,
};
use crate::{
    lang::syntax::Language,
    lsp::{self, Server},
};

/// Чего редактор ждёт в ответ на запрос.
pub(crate) enum Asked {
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
    Info(PathBuf, u64, crate::lang::hover::Word),
    /// Семантических токенов файла с этим номером текста.
    Tokens(PathBuf, u64),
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
        }
    }
}

/// Запущенный языковой сервер и то, что редактор ему уже сообщил.
pub(crate) struct Service {
    pub(crate) server: Server,
    /// Сервер ответил на `initialize`.
    pub(crate) ready: bool,
    pub(crate) asked: HashMap<u64, Asked>,
    /// Файлы, открытые у сервера: номер текста, который он знает, и номер версии.
    pub(crate) opened: HashMap<PathBuf, (u64, i64)>,
    /// Вопрос, заданный до готовности сервера.
    pub(crate) wanted: Option<Question>,
    pub(crate) indexing: Indexing,
    /// Класс цвета каждого вида семантических токенов сервера; пусто - сервер их не даёт.
    pub(crate) legend: Vec<Option<crate::lang::syntax::Class>>,
    pub(crate) started: Instant,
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
enum Note {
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
    fn note(&mut self, progress: Option<lsp::Progress>) -> Note {
        match progress {
            Some(lsp::Progress::Begin) => self.working += 1,
            Some(lsp::Progress::End) => {
                self.working = self.working.saturating_sub(1);
                self.scanned = true;
            }
            Some(lsp::Progress::Report) => return Note::Report,
            None => return Note::Other,
        }

        Note::Changed
    }
}

impl Service {
    /// Вопросы к серверу пока придержаны: он ещё не закончил первый скан проекта.
    pub(crate) fn scanning(&self) -> bool {
        self.indexing.busy() && !self.indexing.scanned
    }

    /// Забывает ожидаемые ответы, для которых `stale` верно, и просит сервер не отвечать на них.
    pub(crate) fn cancel(&mut self, stale: impl Fn(&Asked) -> bool) {
        let ids: Vec<u64> = (self.asked.iter())
            .filter(|(_, asked)| stale(asked))
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            self.asked.remove(&id);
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
    Info(crate::lang::hover::Word),
}

impl Kind {
    pub(crate) fn method(&self) -> &'static str {
        match self {
            Kind::Places(places, ..) => places.method(),
            Kind::Target(_) | Kind::Parent(_) => "textDocument/definition",
            Kind::Complete => "textDocument/completion",
            Kind::Info(_) => "textDocument/hover",
        }
    }
}

impl App {
    /// Забывает ожидаемые ответы, для которых `stale` верно, у всех серверов и просит серверы
    /// не отвечать на них.
    pub(crate) fn cancel(&mut self, stale: impl Fn(&Asked) -> bool) {
        for service in self.lsp.services.values_mut() {
            service.cancel(&stale);
        }
    }

    /// Сообщает готовому языковому серверу текст вкладки `index`, если он его не знает: в ответ
    /// сервер присылает ошибки файла. Новый файл уходит сразу, правка открытого - после паузы
    /// набора (`Servers::due`), вместе с вопросом о семантических токенах.
    pub(crate) fn tell_server(&mut self, index: usize) {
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
                tell(
                    service,
                    file.to_owned(),
                    language,
                    revision,
                    editor.buffer().snapshot(),
                );
                ask_tokens(service, file, revision);
            }
        }
    }

    /// Пауза набора в файле `path` кончилась: сервер получает его текст, если ещё не знает,
    /// и вопрос о семантических токенах.
    fn tell_settled(&mut self, path: &Path) {
        let Some(index) = self.tab_of(path) else {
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
            tell(
                service,
                path.to_owned(),
                language,
                revision,
                editor.buffer().snapshot(),
            );
        }
        ask_tokens(service, path, revision);
    }

    /// Срабатывают наступившие паузы набора; возвращает ближайший оставшийся срок.
    pub(crate) fn settle_servers(&mut self, now: Instant) -> Option<Instant> {
        let ripe: Vec<PathBuf> = (self.lsp.due.iter())
            .filter(|&(_, &at)| at <= now)
            .map(|(path, _)| path.clone())
            .collect();
        for path in ripe {
            self.lsp.due.remove(&path);
            self.tell_settled(&path);
        }

        self.lsp.due.values().min().copied()
    }

    /// Открыт файл языка `language`: его языковой сервер готовится в фоновом потоке (находится
    /// или ставится) и запускается; команда приходит событием `Provided`. Языку без проекта,
    /// выключенному и уже готовому ничего не нужно.
    pub(crate) fn warm(&mut self, language: Language) {
        let module = language.module();
        if !self.has_project()
            || !self.settings.languages[module]
            || self.lsp.providing.contains(&module)
            || self.lsp.held.contains(&module)
        {
            return;
        }
        if let Some(command) = self.lsp.provided.get(&module).cloned() {
            return self.serve(&command, module);
        }
        self.lsp.providing.insert(module);
        let (custom, proxy) = (self.settings.servers[module].clone(), self.proxy.clone());
        self.begin(Work::Providing);
        proxy.spawn(move || Event::Provided(module, lsp::provide(module, &custom)));
    }

    /// Команда языкового сервера модуля `module` готова либо сервер не удалось поставить.
    pub(crate) fn provided(
        &mut self,
        module: usize,
        command: Result<Option<lsp::Program>, String>,
    ) {
        self.lsp.providing.remove(&module);
        if self.lsp.providing.is_empty() {
            self.busy.set(Work::Providing, false);
        }
        match command {
            Ok(command) => {
                let command = command.unwrap_or_default();
                self.lsp.provided.insert(module, command.clone());
                self.serve(&command, module);
                // Вопрос, заданный до готовности сервера, задаётся, если тот же файл ещё показан;
                // после правки - о месте курсора.
                let shown = (self.tabs.get(self.active))
                    .map(|editor| (editor.buffer().path(), editor.buffer().revision()));
                let wish = (self.lsp.wish)
                    .take_if(|(.., (file, _))| shown.is_some_and(|(path, _)| path == file));
                if let Some((method, at, from, (_, revision))) = wish {
                    match shown.is_some_and(|(_, now)| now == revision) {
                        true => self.define_at(method, at, from),
                        false => self.define(method, at),
                    }
                }
                self.redraw();
            }
            Err(error) => {
                self.lsp.held.insert(module);
                self.lsp.wish = None;
                self.fail(error);
            }
        }
    }

    /// Запускает языковой сервер командой `command`, если он не запущен; пустая команда -
    /// сервера у языка нет.
    pub(crate) fn serve(&mut self, command: &[std::ffi::OsString], module: usize) {
        if command.is_empty()
            || self.lsp.services.contains_key(command)
            || !self.settings.languages[module]
        {
            return;
        }
        let root = self.tree.root();
        // В окне просмотра открыт чужой код: rust-analyzer не запускает его сценарии
        // сборки и процедурные макросы.
        let options = match (module == Language::Rust.module(), &self.review.base) {
            (true, Some(_)) => json!({
                "cargo": {"buildScripts": {"enable": false}},
                "procMacro": {"enable": false},
                "checkOnSave": false,
            }),
            _ => Value::Null,
        };
        log!("запуск языкового сервера: {}", lsp::shown(command));
        let proxy = self.proxy.map(|(id, message)| match message {
            Some(message) => Event::Served(id, message),
            None => Event::Stopped(id),
        });
        match Server::start(command, root, proxy) {
            Ok(mut server) => {
                let id = server.request("initialize", lsp::initialize(root, options));
                let service = Service {
                    server,
                    ready: false,
                    asked: HashMap::from([(id, Asked::Start)]),
                    opened: HashMap::new(),
                    wanted: None,
                    indexing: Indexing::default(),
                    legend: Vec::new(),
                    started: Instant::now(),
                };
                self.lsp.services.insert(command.to_vec(), service);
            }
            Err(error) => self.fail(error),
        }
    }

    /// Ответ языкового сервера с номером запуска `id` на запрос редактора.
    pub(crate) fn served(&mut self, id: u64, message: Value) {
        let found = self
            .lsp
            .services
            .iter_mut()
            .find(|(_, service)| service.server.id == id);
        let Some((command, service)) = found else {
            return;
        };
        if message.get("method").and_then(Value::as_str) == Some(lsp::DIAGNOSTICS) {
            return self.diagnosed(id, message.get("params").unwrap_or(&Value::Null));
        }
        if message.get("method").is_some() {
            let done = message
                .pointer("/params/value/percentage")
                .and_then(Value::as_u64);
            let scanning = service.scanning();
            match service.indexing.note(lsp::progress(&message)) {
                // Ход работы: меняется только доля в подписи, и кадр - только если она другая.
                Note::Report => {
                    let busy = service.indexing.busy();
                    let indexed = done.or(self.lsp.indexed).filter(|_| busy);
                    if std::mem::replace(&mut self.lsp.indexed, indexed) != indexed {
                        self.redraw();
                    }
                    return;
                }
                Note::Other => return,
                Note::Changed => {}
            }
            // Доля сделанного, если сервер её сообщает, идёт в подпись индексации.
            let busy = service.indexing.busy();
            self.lsp.indexed = done.or(self.lsp.indexed).filter(|_| busy);
            ask(service);
            // Знаки интерфейсов всех вкладок пересчитываются один раз - когда первый скан
            // закончился.
            let ready = scanning && !service.scanning();
            self.rest();
            if ready {
                let open: Vec<PathBuf> = self
                    .tabs
                    .iter()
                    .map(|editor| editor.buffer().path().to_owned())
                    .collect();
                open.iter().for_each(|path| self.resolve(path));
            }

            return;
        }
        let number = message.get("id").and_then(Value::as_u64);
        let Some(asked) = number.and_then(|number| service.asked.remove(&number)) else {
            return;
        };
        let failure = message.get("error").map(|error| {
            let reason = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or(t(Text::NoExplanation));

            Phrase::ServerSays(&reason).to_string()
        });
        match (asked, failure) {
            (Asked::Start, None) => {
                service.ready = true;
                service.legend = legend(&message);
                service.server.notify("initialized", json!({}), None);
                ask(service);
                // Открытые файлы уходят серверу сразу: он присылает их ошибки.
                (0..self.tabs.len()).for_each(|index| self.tell_server(index));
            }
            (Asked::Start, Some(failure)) => {
                // Сервер, который не начал работу, останавливается и ждёт Ctrl+B, как упавший
                // сразу после запуска.
                let command = command.clone();
                self.lsp.services.remove(&command);
                self.hold(&command);
                self.rest();
                self.fail(Phrase::CtrlBRestarts(&failure).to_string());
            }
            (Asked::Target(file, revision, word), failure) => {
                let places = lsp::locations(message.get("result").unwrap_or(&Value::Null));
                self.answered_hover(
                    file,
                    revision,
                    word,
                    failure.is_none() && !places.is_empty(),
                );
            }
            (Asked::Complete(file, revision), None) => {
                let result = message.get("result").unwrap_or(&Value::Null);
                self.completed(file, revision, result);
            }
            (Asked::Complete(..), Some(failure)) => log!("дополнение: {failure}"),
            (Asked::Info(file, revision, word), None) => {
                let result = message.get("result").unwrap_or(&Value::Null);
                self.answered_info((file, revision, word), result);
            }
            (Asked::Info(..), Some(_)) => {}
            (Asked::Tokens(file, revision), None) => {
                let data = message.pointer("/result/data").and_then(Value::as_array);
                let numbers: Vec<u64> = data
                    .map(|data| data.iter().filter_map(Value::as_u64).collect())
                    .unwrap_or_default();
                let tokens = crate::lang::semantic_tokens::decode(&numbers, &service.legend);
                self.tokens_arrived(file, revision, tokens);
            }
            (Asked::Tokens(..), Some(failure)) => log!("семантическая подсветка: {failure}"),
            (Asked::Parent(file, interface), _) => {
                let places = lsp::locations(message.get("result").unwrap_or(&Value::Null));
                self.answered_parent(file, interface, places);
            }
            (Asked::Places(file, revision, method, at, from), failure) => {
                let places = lsp::locations(message.get("result").unwrap_or(&Value::Null));
                let answer = match failure {
                    Some(failure) => Err(failure),
                    None => Ok(places),
                };
                self.answered_places((file, revision), (method, at, from), answer);
            }
        }
    }

    /// Языковой сервер с номером запуска `id` завершился: проработавший долго запускается
    /// заново, упавший сразу ждёт вопроса о местах (Ctrl+B).
    pub(crate) fn stopped(&mut self, id: u64) {
        let Some(command) = (self.lsp.services.iter())
            .find(|(_, service)| service.server.id == id)
            .map(|(command, _)| command.clone())
        else {
            return;
        };
        let service = self.lsp.services.remove(&command);
        let lived = service.is_some_and(|service| service.started.elapsed() >= SHORT_LIFE);
        // Ошибки остановленного сервера уже никто не обновит.
        self.unserve(id);
        self.rest();
        match lived {
            true => {
                self.warm_open();
                self.say(t(Text::ServerRestarted).into());
            }
            false => {
                self.hold(&command);
                self.fail(Phrase::CtrlBRestarts(&t(Text::ServerStopped)).to_string());
            }
        }
    }

    /// Модули языков сервера `command` ждут Ctrl+B: открытие файла его не запускает.
    fn hold(&mut self, command: &lsp::Program) {
        let modules = (self.lsp.provided.iter())
            .filter(|(_, provided)| *provided == command)
            .map(|(&module, _)| module);
        self.lsp.held.extend(modules.collect::<Vec<_>>());
    }

    /// Запускает серверы языков открытых вкладок, которые ещё не запущены.
    pub(crate) fn warm_open(&mut self) {
        let open: HashSet<_> = (0..self.tabs.len())
            .filter_map(|index| self.language(index))
            .collect();
        open.into_iter().for_each(|language| self.warm(language));
    }

    /// Останавливает серверы, которые не нужны ни одному из включённых языков `languages`;
    /// `true` - что-то остановлено.
    pub(crate) fn retire(&mut self, languages: &[bool]) -> bool {
        let provided = &self.lsp.provided;
        let mut retired = Vec::new();
        self.lsp.services.retain(|command, service| {
            let kept =
                (provided.iter()).any(|(&module, kept)| languages[module] && kept == command);
            if !kept {
                retired.push(service.server.id);
            }

            kept
        });
        let any = !retired.is_empty();
        retired.into_iter().for_each(|id| self.unserve(id));
        self.rest();

        any
    }

    /// Забывает ошибки сервера с номером запуска `id` и вопросы об интерфейсах без ответа:
    /// их зададут снова.
    fn unserve(&mut self, id: u64) {
        self.defs.parents.retain(|_, parent| parent.is_some());
        let files = self.problems.served.remove(&id).unwrap_or_default();
        self.remerge_many(files.keys().map(PathBuf::as_path));
    }

    /// Проект сменился: серверы прежнего проекта останавливаются, их ошибки забываются.
    pub(crate) fn stop_servers(&mut self) {
        self.lsp.services.clear();
        self.lsp.held.clear();
        self.defs.parents.retain(|_, parent| parent.is_some());
        self.defs.declared.clear();
        self.problems.served.clear();
        self.remerge_all();
        self.rest();
    }

    /// Вкладка файла закрыта или файл переименован: серверы забывают свой текст файла
    /// и читают его с диска, вопрос о нём отменяется.
    pub(crate) fn shut(&mut self, file: &Path) {
        for service in self.lsp.services.values_mut() {
            if service.opened.remove(file).is_some() {
                let document = json!({"textDocument": {"uri": lsp::uri(file)}});
                service
                    .server
                    .notify("textDocument/didClose", document, None);
            }
            service.wanted.take_if(|question| question.file == file);
        }
        for served in self.problems.served.values_mut() {
            served.remove(file);
        }
        self.remerge(file);
        self.problems.tip = None;
        self.rest();
    }

    /// Подпись в строке статуса о серверах: идёт индексация проекта либо вопрос ждёт ответа.
    pub(crate) fn rest(&mut self) {
        let waiting = |service: &Service| {
            let places = |asked| matches!(asked, &Asked::Places(..));

            service.wanted.is_some() || service.asked.values().any(places)
        };
        let services = || self.lsp.services.values();
        let now = if services().any(Service::scanning) {
            Some(Work::Indexing)
        } else if services().any(waiting) {
            Some(Work::Defining)
        } else if services().any(|service| service.indexing.busy()) {
            Some(Work::Referencing)
        } else {
            None
        };
        for work in [Work::Defining, Work::Indexing, Work::Referencing] {
            self.busy.set(work, now == Some(work));
        }
        self.redraw();
    }
}

/// Классы цвета видов семантических токенов из ответа на `initialize`; пусто - сервер их
/// не даёт или не умеет отдавать весь файл сразу.
pub(crate) fn legend(message: &Value) -> Vec<Option<crate::lang::syntax::Class>> {
    let provider = message.pointer("/result/capabilities/semanticTokensProvider");
    let full = provider
        .and_then(|provider| provider.get("full"))
        .is_some_and(|full| full.as_bool() == Some(true) || full.is_object());
    let types = provider
        .and_then(|provider| provider.pointer("/legend/tokenTypes"))
        .and_then(Value::as_array)
        .filter(|_| full);

    types
        .map(|types| {
            (types.iter())
                .map(|kind| crate::lang::semantic_tokens::class(kind.as_str().unwrap_or_default()))
                .collect()
        })
        .unwrap_or_default()
}

/// Отправляет готовому серверу отложенный вопрос, когда он закончил первый скан проекта.
pub(crate) fn ask(service: &mut Service) {
    if service.scanning() {
        return;
    }
    if let Some(question) = service.wanted.take() {
        send(service, question);
    }
}

/// Отправляет серверу текст файла `file` с номером текста `revision`: открывает файл у сервера или
/// заменяет его текст.
pub(crate) fn tell(
    service: &mut Service,
    file: PathBuf,
    language: Language,
    revision: u64,
    text: Snapshot,
) {
    let address = lsp::uri(&file);
    match service.opened.get(&file).copied() {
        Some((_, version)) => {
            service.opened.insert(file, (revision, version + 1));
            let document = json!({"uri": address, "version": version + 1});
            let params = json!({"textDocument": document, "contentChanges": [{"text": ""}]});
            let text = Some((text, "/params/contentChanges/0/text"));
            service
                .server
                .notify("textDocument/didChange", params, text);
        }
        None => {
            service.opened.insert(file, (revision, 1));
            let document =
                json!({"uri": address, "languageId": language.id(), "version": 1, "text": ""});
            let text = Some((text, "/params/textDocument/text"));
            service.server.notify(
                "textDocument/didOpen",
                json!({"textDocument": document}),
                text,
            );
        }
    }
}

/// Спрашивает семантические токены текста `revision` файла `file`; прежний вопрос о них
/// отменяется и у сервера: ответ устарел бы.
fn ask_tokens(service: &mut Service, file: &Path, revision: u64) {
    if service.legend.is_empty() {
        return;
    }
    service.cancel(|asked| matches!(asked, Asked::Tokens(known, _) if known == file));
    let document = json!({"textDocument": {"uri": lsp::uri(file)}});
    let id = (service.server).request("textDocument/semanticTokens/full", document);
    service
        .asked
        .insert(id, Asked::Tokens(file.to_owned(), revision));
}

/// Отправляет серверу вопрос: сначала текст файла, если сервер его не знает или знает другой.
pub(crate) fn send(service: &mut Service, question: Question) {
    let (address, revision) = (lsp::uri(&question.file), question.revision);
    let known = service.opened.get(&question.file).map(|(known, _)| *known);
    if known != Some(revision) {
        tell(
            service,
            question.file.clone(),
            question.language,
            revision,
            question.text,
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
        _ => {}
    }
    let id = service.server.request(question.kind.method(), params);
    let file = question.file;
    let asked = match question.kind {
        Kind::Places(method, at, from) => Asked::Places(file, revision, method, at, from),
        Kind::Target(word) => Asked::Target(file, revision, word),
        Kind::Parent(interface) => Asked::Parent(file, interface),
        Kind::Complete => Asked::Complete(file, revision),
        Kind::Info(word) => Asked::Info(file, revision, word),
    };
    service.asked.insert(id, asked);
}

/// Языковые серверы: запущенные, готовые и готовящиеся команды, ход индексации, отложенный вопрос.
#[derive(Default)]
pub(crate) struct Servers {
    /// Запущенные языковые серверы по командам запуска и команды языков из настроек.
    pub(crate) services: HashMap<lsp::Program, Service>,
    /// Готовые команды языковых серверов по номерам модулей языков (пустая - сервера у языка
    /// нет) и модули, серверы которых сейчас готовятся.
    pub(crate) provided: HashMap<usize, lsp::Program>,
    pub(crate) providing: HashSet<usize>,
    /// Модули, сервер которых упал сразу после запуска или не подготовился: открытие файла
    /// его не запускает, запускают Ctrl+B, смена команды в настройках и смена проекта.
    pub(crate) held: HashSet<usize>,
    /// Сколько процентов проекта проиндексировал языковой сервер, если он это сообщает.
    pub(crate) indexed: Option<u64>,
    /// Вопрос о местах, заданный, пока сервер языка готовился: точка списка, место вопроса,
    /// файл и номер его текста.
    pub(crate) wish: Option<(Places, Spot, Cursor, (PathBuf, u64))>,
    /// Файлы с правкой, которая уйдёт серверу после паузы набора, и срок паузы.
    pub(crate) due: HashMap<PathBuf, Instant>,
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_that_stops_at_once_waits_for_ctrl_b() {
        let (mut app, events) = crate::app::tests::with_tab("stops.php", "<?php\n");
        app.tree = pepe_core::Tree::new(std::env::temp_dir());
        let php = Language::Php.module();
        let command: lsp::Program = vec!["true".into()];
        app.lsp.provided.insert(php, command.clone());
        app.warm(Language::Php);
        let id = app.lsp.services[&command].server.id;
        while !matches!(events.recv_timeout(Duration::from_secs(10)), Ok(Event::Stopped(stopped)) if stopped == id)
        {
        }
        app.stopped(id);
        app.warm(Language::Php);
        assert!(app.lsp.services.is_empty());
        app.define(Places::Definition, None);
        assert!(app.lsp.services.contains_key(&command));
    }

    #[test]
    fn edit_reaches_the_server_after_the_typing_pause() {
        let (mut app, _events) = crate::app::tests::with_tab("typed.php", "<?php\n");
        let (typed, other) = (PathBuf::from("/p/typed.php"), PathBuf::from("/p/other.php"));
        let now = Instant::now();
        app.lsp.due.insert(typed.clone(), now);
        app.lsp.due.insert(other.clone(), now + TYPING);
        assert_eq!(app.settle_servers(now), Some(now + TYPING));
        assert!(!app.lsp.due.contains_key(&typed) && app.lsp.due.contains_key(&other));
        assert_eq!(app.settle_servers(now + TYPING), None);
        assert!(app.lsp.due.is_empty());
    }

    #[test]
    fn server_refusing_to_start_waits_for_ctrl_b() {
        let (mut app, _events) = crate::app::tests::with_tab("refuses.php", "<?php\n");
        app.tree = pepe_core::Tree::new(std::env::temp_dir());
        let php = Language::Php.module();
        let command: lsp::Program = vec!["cat".into()];
        app.lsp.provided.insert(php, command.clone());
        app.warm(Language::Php);
        let service = &app.lsp.services[&command];
        let (id, &asked) = (service.server.id, service.asked.keys().next().unwrap());
        app.served(id, json!({"id": asked, "error": {"message": "нет"}}));
        assert!(app.lsp.held.contains(&php));
        app.warm(Language::Php);
        assert!(app.lsp.services.is_empty());
        app.define(Places::Definition, None);
        assert!(app.lsp.services.contains_key(&command));
    }

    #[test]
    fn failed_preparation_waits_for_ctrl_b() {
        let (mut app, _events) = crate::app::tests::with_tab("failed.php", "<?php\n");
        app.tree = pepe_core::Tree::new(std::env::temp_dir());
        let php = Language::Php.module();
        // Своя команда: подготовка ничего не ставит.
        app.settings.servers[php] = "true".into();
        app.provided(php, Err("нет сети".into()));
        app.warm(Language::Php);
        assert!(app.lsp.providing.is_empty());
        app.define(Places::Definition, None);
        assert!(app.lsp.providing.contains(&php));
    }

    #[test]
    fn first_finished_work_ends_the_scan_later_works_only_keep_busy() {
        let mut indexing = Indexing::default();
        let scanning = |indexing: &Indexing| indexing.busy() && !indexing.scanned;
        let note = |indexing: &mut Indexing, message: Value| indexing.note(lsp::progress(&message));
        let work =
            |kind: &str| json!({"method": "$/progress", "params": {"value": {"kind": kind}}});
        assert_eq!(note(&mut indexing, work("begin")), Note::Changed);
        assert!(scanning(&indexing));
        assert_eq!(note(&mut indexing, work("report")), Note::Report);
        let log = json!({"method": "window/logMessage"});
        assert_eq!(note(&mut indexing, log), Note::Other);
        assert_eq!(note(&mut indexing, work("end")), Note::Changed);
        assert!(!indexing.busy() && indexing.scanned);
        // Полная индексация после скана: сервер занят, но вопросы не ждут.
        note(&mut indexing, json!({"method": "indexingStarted"}));
        assert!(indexing.busy() && !scanning(&indexing));
        note(&mut indexing, json!({"method": "indexingEnded"}));
        note(&mut indexing, json!({"method": "indexingEnded"}));
        assert!(!indexing.busy());
    }

    #[test]
    fn legend_is_taken_only_from_a_full_token_provider() {
        let full = json!({"result": {"capabilities": {"semanticTokensProvider": {
            "full": true, "legend": {"tokenTypes": ["class", "nothing-known"]}}}}});
        let legend = legend(&full);
        assert_eq!(legend.len(), 2);
        assert_eq!(legend[0], crate::lang::semantic_tokens::class("class"));
        let ranged = json!({"result": {"capabilities": {"semanticTokensProvider": {
            "range": true, "legend": {"tokenTypes": ["class"]}}}}});
        assert!(super::legend(&ranged).is_empty());
    }
}
