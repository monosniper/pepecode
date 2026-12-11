//! Языковые серверы: состояние и паузы набора; вопросы - `questions`, текст файлов - `sync`,
//! запуск и остановка - `lifecycle`, разбор того, что сервер присылает, - `answers`. Сами
//! вопросы о местах, словах и интерфейсах задаёт `code_nav`.

use crate::app::ask::Never;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{Duration, Instant},
};

use lsp_types::{CancelParams, NumberOrString, OneOf, notification::Cancel};
use pepe_core::{Cursor, Snapshot};

use crate::text::{Text, t};
use crate::{
    chrome::busy::msg::{BackgroundWork, BusyMsg},
    lang::syntax::Language,
    lsp::{self, Server},
};

pub(crate) mod answers;
mod asks;
pub(crate) mod lifecycle;
pub(crate) mod questions;
pub(crate) mod replies;
pub(crate) mod sync;

pub(crate) use questions::ask;
use sync::send_text;

/// Чего редактор ждёт в ответ на запрос.
#[derive(Debug, Clone)]
pub(crate) enum PendingRequest {
    /// Ответа на `initialize`: после него сервер готов к вопросам.
    Start,
    /// Мест определения, реализации или использования для файла с этим номером текста,
    /// точка, у которой встанет список мест, и место, о котором спросили.
    Places(PathBuf, u64, Places, Spot, Cursor),
    /// Иерархии типов ради знаков у методов.
    Hierarchy(crate::lang::code_nav::Step),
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
    /// Быстрых исправлений у места файла с этим номером текста.
    Fixes(PathBuf, u64, Cursor),
    /// Правки быстрого исправления для файла с этим номером текста.
    Resolved(PathBuf, u64),
    /// Подсказок в коде строк файла с этим номером текста.
    Inlays(PathBuf, u64, std::ops::Range<usize>),
}

/// Вопрос серверу: всё о файле и месте на момент вопроса.
#[derive(Debug)]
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
#[derive(Debug)]
pub(crate) struct Service {
    pub(crate) server: Server,
    /// Сервер ответил на `initialize`.
    pub(crate) ready: bool,
    pub(crate) asked: HashMap<u64, PendingRequest>,
    /// Файлы, открытые у сервера: номер текста, который он знает, и номер версии.
    pub(crate) opened: HashMap<PathBuf, (u64, i32)>,
    /// Вопрос, заданный до готовности сервера.
    pub(crate) wanted: Option<Question>,
    pub(crate) indexing: Indexing,
    /// Класс цвета каждого вида семантических токенов сервера; пусто - сервер их не даёт.
    pub(crate) legend: Vec<Option<crate::lang::syntax::Class>>,
    pub(crate) abilities: ServerCapabilities,
    pub(crate) started: Instant,
}

/// Что сервер объявил в ответе на `initialize`, кроме легенды токенов.
#[derive(Debug, Default)]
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
    /// Сервер отдаёт иерархию типов (`typeHierarchyProvider`): по ней у методов знаки.
    pub(crate) hierarchy: bool,
}

impl ServerCapabilities {
    /// Возможности, объявленные сервером в ответе на `initialize`.
    pub(crate) fn of(capabilities: &lsp_types::ServerCapabilities) -> Self {
        let signature = (capabilities.signature_help_provider.as_ref()).map(|provider| {
            (provider.trigger_characters.iter().flatten())
                .filter_map(|it| it.chars().next())
                .collect()
        });
        let actions = match capabilities.code_action_provider {
            Some(lsp_types::CodeActionProviderCapability::Simple(offered)) => offered,
            Some(lsp_types::CodeActionProviderCapability::Options(_)) => true,
            None => false,
        };

        Self {
            sync: sync::incremental(capabilities),
            signature,
            symbols: matches!(
                capabilities.document_symbol_provider,
                Some(OneOf::Left(true) | OneOf::Right(_))
            ),
            actions,
            inlays: matches!(
                capabilities.inlay_hint_provider,
                Some(OneOf::Left(true) | OneOf::Right(_))
            ),
            hierarchy: false,
        }
    }
}

/// Сервер, проработавший меньше, после остановки сам не перезапускается: он падает при запуске.
pub(crate) const SHORT_LIFE: Duration = Duration::from_secs(60);
/// Пауза набора, после которой правка уходит языковому серверу.
pub(crate) const TYPING: Duration = Duration::from_millis(300);

/// Работы сервера (индексация проекта) по его уведомлениям `$/progress`.
#[derive(Debug, Default)]
pub(crate) struct Indexing {
    /// Сколько работ сервер начал и не закончил.
    working: usize,
    /// Первая работа сервера закончена. Вопросы ждут только её: это быстрый скан классов,
    /// без которого ответ был бы по неполному индексу. Следующие работы (полная индексация
    /// ради поиска использований) идут минутами, и вопросы их не ждут.
    scanned: bool,
    /// Доля сделанного у каждой идущей работы по её метке: работ бывает несколько сразу, и
    /// подпись показывает их среднее, а не долю той, что сообщила последней.
    shares: HashMap<String, u64>,
}

/// Что уведомление сделало с работами сервера.
#[derive(Debug, PartialEq)]
pub(crate) enum ProgressUpdate {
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

    /// Доля сделанного всех идущих работ: среднее по работам, назвавшим свою долю.
    pub(crate) fn share(&self) -> Option<u64> {
        let count = self.shares.len() as u64;
        (count > 0).then(|| self.shares.values().sum::<u64>() / count)
    }

    /// Запоминает долю `done` работы с меткой `token` (`kind` - вид уведомления); законченная
    /// работа забывается.
    pub(crate) fn note_share(
        &mut self,
        kind: Option<&lsp::Progress>,
        token: String,
        done: Option<u64>,
    ) {
        match (kind, done) {
            (Some(lsp::Progress::End), _) => {
                self.shares.remove(&token);
            }
            (Some(_), Some(done)) => {
                self.shares.insert(token, done.min(100));
            }
            _ => {}
        }
        if self.working == 0 {
            self.shares.clear();
        }
    }

    /// Уведомление о ходе работы `progress`; `None` - уведомление не о работе.
    pub(crate) fn note(&mut self, progress: Option<lsp::Progress>) -> ProgressUpdate {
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
            // Номер вне `i32` протокол назвать не даёт: отмена - лишь просьба, её можно опустить.
            if let Ok(id) = i32::try_from(id) {
                let params = CancelParams {
                    id: NumberOrString::Number(id),
                };
                self.server.notify::<Cancel>(params, None);
            }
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

/// Что спрашивают о месте в тексте.
#[derive(Debug)]
pub(crate) enum Kind {
    /// Мест определения, реализации или использования, точка их списка и место вопроса.
    Places(Places, Spot, Cursor),
    /// Есть ли определение у слова под указателем при зажатом Ctrl: строка и границы слова.
    Target((usize, usize, usize)),
    /// Вариантов дополнения.
    Complete,
    /// Подсказки о слове под указателем.
    Info(crate::lang::hover::WordSpan),
    /// Параметров вызова у курсора.
    Signature(crate::lang::signature::Call),
    /// Быстрых исправлений у курсора; замечания сервера у курсора - контекст вопроса.
    Fixes(Vec<lsp_types::Diagnostic>),
}

/// Языковые серверы: запущенные, готовые и готовящиеся команды, ход индексации, отложенный вопрос.
#[derive(Debug, Default)]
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
    fn of(&mut self, language: Language) -> Option<&mut Service> {
        let command = self.provided.get(&language.module())?;

        self.services.get_mut(command)
    }

    /// Запущенный сервер языка `language`, готовый к вопросам; `scan` - и закончивший первый
    /// скан проекта.
    fn ready(&mut self, language: Language, scan: bool) -> Option<&mut Service> {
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
    pub(crate) fn commands_changed(
        &mut self,
        before: &[lsp::registry::Custom],
        after: &[lsp::registry::Custom],
    ) {
        (self.provided).retain(|&module, _| before[module] == after[module]);
        (self.deferred_start).retain(|&module| before[module] == after[module]);
    }

    /// Подпись состояния языка `module` на экране настроек; `on` - язык включён, `served` -
    /// у него есть языковой сервер.
    pub(crate) fn language_state(&self, module: usize, on: bool, served: bool) -> &'static str {
        match (on, self.provided.get(&module)) {
            (false, _) => t(Text::LanguageOff),
            _ if !served => "",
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::App;

    /// Готовый сервер PHP-заглушка (`sleep`) с возможностями `abilities`: вопросы к нему
    /// остаются ждущими. Возвращает его команду.
    pub(crate) fn serving(app: &mut App, abilities: ServerCapabilities) -> lsp::Program {
        let dir = crate::infra::util::TempDir::new("serving");
        let proxy = (app.proxy).map(|(id, message)| match message {
            Some(message) => crate::app::Event::Lsp(crate::app::LspEvent::Reply(id, message)),
            None => crate::app::Event::Lsp(crate::app::LspEvent::Stopped(id)),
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
        app.parts
            .lsp
            .provide(Language::Php.module(), command.clone());
        app.parts.lsp.add_service(command.clone(), service);

        command
    }

    #[test]
    fn language_row_tells_what_its_server_is_doing() {
        let php = Language::Php.module();
        let mut lsp = Servers::default();
        assert_eq!(lsp.language_state(php, false, true), "выключен");
        assert_eq!(
            lsp.language_state(php, true, true),
            "сервер - с первым файлом"
        );
        lsp.providing.insert(php);
        assert_eq!(lsp.language_state(php, true, true), "готовлю сервер…");
        lsp.providing.clear();
        lsp.provided.insert(php, Vec::new());
        assert_eq!(lsp.language_state(php, true, true), "только подсветка");
        let markdown = Language::Markdown.module();
        assert_eq!(lsp.language_state(markdown, true, false), "");
    }

    #[test]
    fn abilities_are_read_from_the_initialize_answer() {
        let of = |capabilities: serde_json::Value| {
            let answer = serde_json::json!({"capabilities": capabilities});
            let answer = lsp::parse::<lsp_types::request::Initialize>(answer).unwrap();

            ServerCapabilities::of(&answer.capabilities)
        };
        let abilities = of(serde_json::json!({
            "signatureHelpProvider": {"triggerCharacters": ["(", ","]},
            "documentSymbolProvider": {"label": "x"},
            "codeActionProvider": {"codeActionKinds": ["quickfix"]},
            "inlayHintProvider": {"resolveProvider": false},
        }));
        assert_eq!(abilities.signature, Some(vec!['(', ',']));
        assert!(abilities.symbols && abilities.sync.is_none());
        assert!(abilities.actions && abilities.inlays);
        let bare = of(serde_json::json!({
            "documentSymbolProvider": false,
            "codeActionProvider": false,
            "inlayHintProvider": {"documentSelector": null},
        }));
        assert!(bare.signature.is_none() && !bare.symbols && !bare.actions);
        assert!(bare.inlays, "параметры регистрации - тоже согласие");
        let simple = of(serde_json::json!({"codeActionProvider": true, "inlayHintProvider": true}));
        assert!(simple.actions && simple.inlays);
    }

    #[test]
    fn edit_reaches_the_server_after_the_typing_pause() {
        let (mut app, _events) = crate::app::tests::with_tab("typed.php", "<?php\n");
        let (typed, other) = (PathBuf::from("/p/typed.php"), PathBuf::from("/p/other.php"));
        let now = Instant::now();
        app.parts.lsp.due.insert(typed.clone(), now);
        app.parts.lsp.due.insert(other.clone(), now + TYPING);
        app.deadlines(now);
        let next = crate::app::Component::next_deadline(&*app.parts.lsp).map(|(at, _)| at);
        assert_eq!(next, Some(now + TYPING));
        assert!(!app.parts.lsp.due.contains_key(&typed) && app.parts.lsp.due.contains_key(&other));
        app.deadlines(now + TYPING);
        assert!(app.parts.lsp.due.is_empty());
    }
}

#[cfg(test)]
mod indexing_tests {
    use super::*;

    #[test]
    fn share_of_several_works_is_their_average_not_the_last_report() {
        let mut indexing = Indexing::default();
        let begin = Some(&lsp::Progress::Begin);
        let report = Some(&lsp::Progress::Report);
        indexing.note(Some(lsp::Progress::Begin));
        indexing.note_share(begin, "a".into(), Some(10));
        indexing.note(Some(lsp::Progress::Begin));
        indexing.note_share(begin, "b".into(), Some(90));
        assert_eq!(indexing.share(), Some(50));
        // Отчёты двух работ вперемешку не дёргают подпись туда-обратно.
        indexing.note_share(report, "a".into(), Some(20));
        assert_eq!(indexing.share(), Some(55));
        indexing.note_share(report, "b".into(), Some(91));
        assert_eq!(indexing.share(), Some(55));
        indexing.note(Some(lsp::Progress::End));
        indexing.note_share(Some(&lsp::Progress::End), "b".into(), None);
        assert_eq!(indexing.share(), Some(20));
        indexing.note(Some(lsp::Progress::End));
        indexing.note_share(Some(&lsp::Progress::End), "a".into(), None);
        assert_eq!(indexing.share(), None);
    }
}

/// Имя срока в трассе.
const PAUSE_DEADLINE: &str = "пауза набора";

impl crate::app::Component for Servers {
    const PART: crate::app::Part = crate::app::Part::Servers;
    type Msg = crate::app::Silent<Self>;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {
        msg.never()
    }

    /// Закрытый текст: серверы забывают его и читают файл с диска, вопрос о нём снят;
    /// сменилось, чем заняты серверы, - подпись в строке статуса.
    fn on_fact(
        &mut self,
        fact: &crate::app::Fact,
        _: &mut crate::app::Cx,
        fx: &mut crate::app::Fx<Self>,
    ) {
        let was = self.activity();
        match fact {
            crate::app::Fact::Closed { path, .. } => self.close_file(path),
            crate::app::Fact::Resynced(state) => {
                let gone: Vec<PathBuf> = (self.services.values())
                    .flat_map(|service| service.opened.keys())
                    .filter(|path| !state.has(path))
                    .cloned()
                    .collect();
                for path in gone {
                    self.close_file(&path);
                }
            }
            _ => return,
        }
        let now = self.activity();
        if now == was {
            return;
        }
        for work in [
            BackgroundWork::Defining,
            BackgroundWork::Indexing,
            BackgroundWork::Referencing,
        ] {
            fx.to(BusyMsg::Set(work, now == Some(work)));
        }
        fx.redraw();
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    /// Ближайшая пауза набора, после которой текст уходит серверу.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        (self.due.values().min()).map(|&at| (at, PAUSE_DEADLINE))
    }

    fn on_deadline(&mut self, now: Instant, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        let ripe: Vec<PathBuf> = (self.due.iter())
            .filter(|&(_, &at)| at <= now)
            .map(|(path, _)| path.clone())
            .collect();
        for path in ripe {
            self.due.remove(&path);
            fx.push(crate::app::Effect::SendText(path));
        }
    }

    /// Отложенный вопрос о местах забывается; серверы работают дальше.
    fn reset_after_panic(&mut self) {
        self.deferred_places = None;
    }
}
