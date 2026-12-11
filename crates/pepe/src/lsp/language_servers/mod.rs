//! Языковые серверы: состояние и паузы набора; вопросы - `questions`, текст файлов - `sync`,
//! запуск и остановка - `lifecycle`, разбор того, что сервер присылает, - `answers`. Сами
//! вопросы о местах, словах и интерфейсах задаёт `code_nav`.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use lsp_types::{CancelParams, NumberOrString, OneOf, notification::Cancel};
use pepe_core::{Change, Cursor};

use crate::text::{Text, t};
use crate::{
    app::{Answer, Cx, Fact, Fx, Part, ask::Asker, ask::Ticket},
    chrome::{
        busy::msg::{BackgroundWork, BusyMsg},
        need::{
            Need,
            msg::{NeedAnswer, NeedMsg},
        },
    },
    editor::texts::msg::{Doc, Held},
    lang::hints::msg::Call,
    lang::syntax::Language,
    lsp::{
        self, Server,
        msg::{FixesQuery, Kind, PlacesQuery, Question, ServersAnswer, ServersMsg, Why, WordSpan},
        registry,
    },
};

pub(crate) mod answers;
mod asks;
pub(crate) mod lifecycle;
mod places;
pub(crate) mod questions;
pub(crate) mod replies;
pub(crate) mod sync;

use sync::send_text;

/// Чего редактор ждёт в ответ на запрос.
#[derive(Debug, Clone)]
pub(crate) enum PendingRequest {
    /// Ответа на `initialize`: после него сервер готов к вопросам.
    Start,
    /// Мест определения, реализации или использования для файла с этим номером текста и место,
    /// о котором спросили.
    Places(PathBuf, u64, Places, Cursor),
    /// Иерархии типов ради знаков у методов.
    Hierarchy(crate::lang::nav::code_nav::Step),
    /// Есть ли определение у слова под указателем: файл, номер текста, строка и границы
    /// слова в символах.
    Target(PathBuf, u64, (usize, usize, usize)),
    /// Вариантов дополнения для файла с этим номером текста.
    Complete(PathBuf, u64),
    /// Подсказки о слове под указателем: файл, номер его текста и слово.
    Info(PathBuf, u64, WordSpan),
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

/// Запущенный языковой сервер и то, что редактор ему уже сообщил.
#[derive(Debug)]
pub(crate) struct Service {
    pub(crate) server: Server,
    /// Сервер ответил на `initialize`.
    pub(crate) ready: bool,
    pub(crate) asked: HashMap<u64, PendingRequest>,
    /// Файлы, открытые у сервера: номер текста, который он знает, и номер версии.
    pub(crate) opened: HashMap<PathBuf, (u64, i32)>,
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
            self.withdraw(id);
        }
    }

    /// Запрос `id` больше не ждёт ответа: он отменяется и у сервера.
    fn withdraw(&mut self, id: u64) {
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

/// Какие места кода спрашиваются у сервера.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Places {
    Definition,
    Implementation,
    References,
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
    /// Вопрос о местах, заданный, пока команда сервера языка находилась или ставилась: модуль
    /// языка и право ответа (`Deferred` - когда команда готова).
    deferred: Option<(usize, Asker<Servers>)>,
    /// Вопрос о местах, ждущий готовности сервера (запуск, первый скан), и право ответа.
    wanted: Option<(Question, Asker<Servers>)>,
    /// Файлы с правкой, которая уйдёт серверу после паузы набора, и срок паузы.
    due: HashMap<PathBuf, Instant>,
    /// Копии открытых текстов (`Opened`, `Edited`, `Resynced`): из них текст - серверам.
    docs: HashMap<PathBuf, Held>,
    /// Право ответа спросившим по номеру запуска сервера и номеру запроса к нему; право
    /// второго ответа - свежим после ответа из кэша.
    askers: HashMap<(u64, u64), Asker<Servers>>,
    freshers: HashMap<(u64, u64), Asker<Servers>>,
    /// Вопросы о структуре и подсказках в коде файла, ждущие отправки его текста серверу:
    /// последний о файле каждого вида (`true` - о структуре).
    waiting: HashMap<(PathBuf, bool), (Question, Asker<Servers>)>,
    /// Вопросы `Need`, можно ли готовить сервер модуля.
    needing: crate::app::ask::Pending<usize>,
    /// Окно просмотра ветки (Р1), корень проекта запущенных серверов, записи настроек, по
    /// которым готовились команды модулей, номер последнего запуска сервера.
    review: bool,
    root: Option<PathBuf>,
    made: HashMap<usize, registry::Custom>,
    launched: u64,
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

    /// Копия - новая (`changes` - `None`) или после правок `changes`.
    fn held(&mut self, doc: &Doc, changes: Option<&[Change]>) {
        match (self.docs.get_mut(&doc.path), changes) {
            (Some(held), Some(changes)) => held.edited(doc, changes),
            _ => {
                self.docs.insert(doc.path.clone(), Held::new(doc.clone()));
            }
        }
    }

    /// Копия `path` - готовому серверу её языка, если он её не знает: новый для него файл -
    /// сразу, с вопросом о семантических токенах; правка открытого (`now` - момент
    /// правки) - после паузы набора, по её концу (`now` - `None`) - сразу. `true` - сервер знает
    /// нынешний текст.
    fn sync(&mut self, path: &Path, now: Option<Instant>) -> bool {
        let Some(held) = self.docs.get(path).filter(|held| held.doc.supported) else {
            return false;
        };
        let Some(language) = held.doc.parsed_as() else {
            return false;
        };
        let command = self.provided.get(&language.module());
        let service = command.and_then(|command| self.services.get_mut(command));
        let Some(service) = service.filter(|service| service.ready) else {
            return false;
        };
        let (revision, known) = (held.doc.revision, service.opened.get(path).map(|at| at.0));
        match (known, now) {
            (Some(known), Some(_)) if known == revision => return true,
            (Some(_), Some(now)) => {
                self.due.insert(path.to_owned(), now + TYPING);
                return false;
            }
            _ => {}
        }
        if known != Some(revision) {
            let joined = |known, most| pepe_core::joined(held.since(known)?, most);
            let text = held.doc.snapshot.clone();
            send_text(service, path.to_owned(), language, text, joined);
        }
        questions::ask_tokens(service, path, revision);

        true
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

    /// Команды серверов в настройках - `after`: модули, команда которых готовилась по другой
    /// записи, готовят её заново; `true` - такие были.
    fn commands_changed(&mut self, after: &[registry::Custom]) -> bool {
        let made = &self.made;
        let kept = |module: &usize| made.get(module).cloned().unwrap_or_default() == after[*module];
        let before = self.provided.len() + self.deferred_start.len();
        (self.provided).retain(|module, _| kept(module));
        (self.deferred_start).retain(kept);

        self.provided.len() + self.deferred_start.len() != before
    }

    #[cfg(test)]
    pub(crate) fn command(&self, module: usize) -> Option<&lsp::Program> {
        self.provided.get(&module)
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

    /// Вопрос о местах, ждущий готовности сервера.
    #[cfg(test)]
    pub(crate) fn wanted(&self) -> Option<&Question> {
        self.wanted.as_ref().map(|(question, _)| question)
    }

    #[cfg(test)]
    pub(crate) fn asking(&self) -> bool {
        (self.services.values()).any(|service| !service.asked.is_empty())
    }

    #[cfg(test)]
    pub(crate) fn set_indexed(&mut self, indexed: Option<u64>) {
        self.indexed = indexed;
    }

    /// Забывает ожидаемые ответы, для которых `stale` верно, у всех серверов и просит серверы
    /// не отвечать на них.
    pub(crate) fn cancel(&mut self, stale: impl Fn(&PendingRequest) -> bool) {
        for service in self.services.values_mut() {
            service.cancel(&stale);
        }
    }
}

impl Servers {
    /// Вопрос `question` по билету `asker` (C9 шаг 16): у языка нет сервера, сервер не готов
    /// (`scan` - или сканирует проект) или на такой вопрос не отвечает - отказ сразу; о структуре
    /// и подсказках в коде - ждёт, пока сервер узнает текст; иначе прежний вопрос того же вида
    /// отменён, вопрос - серверу, ответ придёт по `asker`. `fresh` - право второго ответа:
    /// ответил кэш - свежий ответ, если он другой, иначе отказ `Gone` сразу.
    fn asked(
        &mut self,
        question: Question,
        scan: bool,
        (asker, fresh): (Asker<Servers>, Option<Asker<Servers>>),
        cx: &Cx,
        fx: &mut Fx<Servers>,
    ) {
        if matches!(question.kind, Kind::Places(_)) {
            return self.places(question, (asker, fresh), cx, fx);
        }
        let command = self.provided.get(&question.language.module());
        if command.is_some_and(|command| command.is_empty()) {
            return refuse((asker, fresh), Why::NoServer, fx);
        }
        if matches!(question.kind, Kind::Inlays(_) | Kind::Symbols) {
            if registry::entry(question.language.module(), &cx.settings.servers).is_none() {
                return refuse((asker, fresh), Why::NoServer, fx);
            }
            // Права второго ответа у вопроса о файле нет: брошено.
            let _abandoned = fresh;
            return self.wait_text(question, asker, fx);
        }
        let service = (command.and_then(|command| self.services.get_mut(command)))
            .filter(|service| service.ready && !(scan && service.scanning()));
        let Some(service) = service else {
            return refuse((asker, fresh), Why::NotReady, fx);
        };
        let signs = service.abilities.signature.as_ref();
        let refusal = match &question.kind {
            Kind::Fixes(_) if !service.abilities.actions => Some(Why::NoFixes),
            Kind::Signature(_) if signs.is_none() => Some(Why::NotReady),
            Kind::Hierarchy(..) if !service.abilities.hierarchy => Some(Why::NotReady),
            Kind::Signature(Call::Typed(sign)) if !signs.is_some_and(|it| it.contains(sign)) => {
                Some(Why::NotTrigger)
            }
            _ => None,
        };
        if let Some(why) = refusal {
            return refuse((asker, fresh), why, fx);
        }
        let kind = std::mem::discriminant(&question.kind);
        service.cancel(|asked| asked_kind(asked).is_some_and(|asked| asked == kind));
        let held =
            (self.docs.get(&question.file)).filter(|held| held.doc.revision == question.revision);
        let id = questions::send(service, question, |known, most| {
            pepe_core::joined(held?.since(known)?, most)
        });
        let key = (service.server.id, id);
        self.askers.insert(key, asker);
        match (fresh, service.server.cached(id)) {
            (Some(fresh), true) => _ = self.freshers.insert(key, fresh),
            (Some(fresh), false) => fx.answer(fresh, ServersAnswer::Refused(Why::Gone)),
            (None, _) => {}
        }
    }

    /// Вопросы, которых серверы больше не ждут (отменены новым того же вида, сервер
    /// остановлен), - спросившим отказ `Gone`.
    fn settle(&mut self, fx: &mut Fx<Servers>) {
        let services = &self.services;
        let waits = |&(server, id): &(u64, u64)| {
            (services.values())
                .any(|service| service.server.id == server && service.asked.contains_key(&id))
        };
        let gone: Vec<(u64, u64)> = (self.askers.keys().chain(self.freshers.keys()))
            .filter(|key| !waits(key))
            .copied()
            .collect();
        for key in gone {
            let fresh = self.freshers.remove(&key);
            match self.askers.remove(&key) {
                Some(asker) => refuse((asker, fresh), Why::Gone, fx),
                None => fresh
                    .into_iter()
                    .for_each(|it| fx.answer(it, ServersAnswer::Refused(Why::Gone))),
            }
        }
        self.unserved(fx);
        self.drop_wanted(fx);
    }

    /// `Reset(part)`: вопросы `part` забыты без ответа и отменены у серверов.
    fn forget_asks(&mut self, part: Part) {
        self.wanted.take_if(|(_, asker)| asker.is_from(part));
        self.deferred.take_if(|(_, asker)| asker.is_from(part));
        let theirs: Vec<(u64, u64)> = (self.askers.iter().chain(self.freshers.iter()))
            .filter(|(_, asker)| asker.is_from(part))
            .map(|(key, _)| *key)
            .collect();
        self.waiting.retain(|_, (_, asker)| !asker.is_from(part));
        for (server, id) in theirs {
            self.freshers.remove(&(server, id));
            self.askers.remove(&(server, id));
            let service = (self.services.values_mut()).find(|service| service.server.id == server);
            if let Some(service) = service {
                service.withdraw(id);
            }
        }
    }

    /// Ответ сервера на вопрос по билету - спросившему по праву `asker`.
    fn tell(asker: Asker<Servers>, answer: Option<replies::Answer>, fx: &mut Fx<Servers>) {
        use replies::Answer;
        match answer {
            Some(Answer::Target(file, revision, word, found)) => {
                fx.answer(asker, ServersAnswer::Target(file, revision, word, found));
            }
            Some(Answer::Info(asked, hover)) => fx.answer(asker, ServersAnswer::Info(asked, hover)),
            Some(Answer::Signature(asked, help)) => {
                fx.answer(asker, ServersAnswer::Signature(asked, help));
            }
            Some(Answer::Inlays(asked, hints)) => {
                fx.answer(asker, ServersAnswer::Inlays(asked, hints))
            }
            Some(Answer::Symbols(file, revision, symbols)) => {
                fx.answer(asker, ServersAnswer::Symbols(file, revision, symbols));
            }
            Some(Answer::Places((file, revision), (places, at), answer)) => {
                let query = PlacesQuery {
                    file,
                    revision,
                    places,
                    at,
                };
                fx.answer(asker, ServersAnswer::Places(query, answer));
            }
            Some(Answer::Hierarchy(step, result)) => {
                fx.answer(asker, ServersAnswer::Hierarchy(step, result));
            }
            Some(Answer::Fixes((file, revision, at), actions)) => {
                let query = FixesQuery { file, revision, at };
                fx.answer(asker, ServersAnswer::Fixes(query, actions));
            }
            Some(Answer::Resolved(file, revision, action)) => {
                let action = action.map(|action| *action);
                fx.answer(asker, ServersAnswer::Resolved(file, revision, action));
            }
            _ => fx.answer(asker, ServersAnswer::Refused(Why::Gone)),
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
        let command: lsp::Program = vec!["sleep".into(), "30".into()];
        // Номер запуска вне счёта `Servers`: другой сервер теста его не получит.
        let (server, _listen) = Server::start(&command, &dir, 1 << 32).unwrap();
        let service = Service {
            server,
            ready: true,
            asked: HashMap::new(),
            opened: HashMap::new(),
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

    /// Номер запуска сервера `command` и номера его запросов, ждущих ответа, о которых `which`.
    pub(crate) fn asked(
        app: &App,
        command: &lsp::Program,
        which: impl Fn(&PendingRequest) -> bool,
    ) -> (u64, Vec<u64>) {
        let service = app.parts.lsp.service(command).unwrap();
        let ids = (service.asked.iter())
            .filter(|(_, asked)| which(asked))
            .map(|(id, _)| *id)
            .collect();

        (service.server.id, ids)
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

impl Servers {
    /// Сервер модуля `module` готовится или ждёт Ctrl+B: открытие файла его не запускает.
    fn waits(&self, module: usize) -> bool {
        self.providing.contains(&module) || self.deferred_start.contains(&module)
    }

    /// Сервер языка `language` готовится (C9 шаг 1): без проекта, у выключенного языка, уже
    /// готовящегося или ждущего Ctrl+B - ничего; команда известна - запуск; сервер, который
    /// ставит редактор, - по ответу `Need`; иначе - свой поток "сервер языка".
    fn prepare(&mut self, language: Language, cx: &Cx, fx: &mut Fx<Servers>) {
        let module = language.module();
        if cx.root.is_none() || !cx.settings.languages[module] || self.waits(module) {
            return;
        }
        if let Some(command) = self.provided.get(&module).cloned() {
            return self.serve(&command, module, cx, fx);
        }
        let entry = registry::entry(module, &cx.settings.servers);
        match &entry {
            Some(entry) if entry.install != registry::Install::Nothing => self.need(language, fx),
            _ => self.provide_command(module, Err(entry), fx),
        }
    }

    /// Сервер модуля `module` готовится в потоке "сервер языка": команда известна (`Ok` -
    /// остановившийся сервер запускается заново) или находится либо ставится по записи
    /// реестра (`Err`, знак подготовки); итог - `Provided`.
    fn provide_command(
        &mut self,
        module: usize,
        command: Result<lsp::Program, Option<registry::Entry>>,
        fx: &mut Fx<Servers>,
    ) {
        if command.is_err() {
            self.providing.insert(module);
            fx.to(BusyMsg::Begin {
                work: BackgroundWork::Providing,
                by: fx.by(),
            });
        }
        #[cfg(test)]
        let command = crate::app::harness::fake::command(module).map_or(command, Ok);
        let job = move || {
            let command = match command {
                Ok(command) => Ok(Some(command)),
                Err(entry) => entry.map(|entry| registry::provide(&entry)).transpose(),
            };

            ServersMsg::Provided { module, command }
        };
        let command = Err(crate::infra::guard::NOTICE.into());
        fx.background(
            PROVIDE_THREAD,
            job,
            ServersMsg::Provided { module, command },
        );
    }
    /// Запускает сервер модуля `module` командой `command` (C9 шаг 5): пустая команда, уже
    /// запущенный, выключенный язык, нет проекта - ничего; вывод процесса читает поток
    /// "языковой сервер", `Initialize` ждёт ответа; не запустился - строка статуса.
    fn serve(
        &mut self,
        command: &[std::ffi::OsString],
        module: usize,
        cx: &Cx,
        fx: &mut Fx<Servers>,
    ) {
        let Some(root) = cx.root.clone() else {
            return;
        };
        if command.is_empty()
            || self.services.contains_key(command)
            || !cx.settings.languages[module]
        {
            return;
        }
        // В окне просмотра открыт чужой код: настройки сервера для него - из записи реестра.
        let options = (self.review)
            .then(|| registry::entry(module, &cx.settings.servers))
            .flatten()
            .and_then(|entry| entry.review);
        log!("запуск языкового сервера: {}", lsp::shown(command));
        self.launched += 1;
        let (mut server, listen) = match Server::start(command, &root, self.launched) {
            Ok(started) => started,
            Err(error) => return fx.to(crate::chrome::notice::msg::NoticeMsg::Fail(error)),
        };
        let asked = server
            .request::<lsp_types::request::Initialize>(lsp::initialize::params(&root, options));
        let lost = ServersMsg::Stopped { id: server.id };
        let service = Service {
            server,
            ready: false,
            asked: HashMap::from([(asked, PendingRequest::Start)]),
            opened: HashMap::new(),
            indexing: Default::default(),
            legend: Vec::new(),
            abilities: Default::default(),
            started: cx.now,
        };
        self.services.insert(command.to_vec(), service);
        fx.stream(SERVER_THREAD, listen, lost, crate::app::Keep::Detach);
    }
}

impl Servers {
    /// Сервер языка `language` ставит редактор: можно ли его готовить - вопрос `Need`; о его
    /// модуле уже спрошено - ничего.
    fn need(&mut self, language: Language, fx: &mut Fx<Self>) {
        let module = language.module();
        if self.needing.asks().any(|&asked| asked == module) {
            return;
        }
        let (ticket, asker) = fx.ask::<Need>();
        self.needing.wait(ticket, module);
        fx.to(NeedMsg::Server { language, asker });
    }

    /// Ответ `Need`: можно - сервер модуля готовится в потоке "сервер языка" (находится или
    /// ставится), команда приходит `Provided`; отказ - модуль не ждёт, следующее открытие
    /// файла спросит снова.
    fn need_answered(&mut self, ticket: Ticket, answer: Answer, cx: &Cx, fx: &mut Fx<Self>) {
        let Some(module) = self.needing.take(ticket) else {
            return;
        };
        let Answer::Need(answer) = answer else {
            return;
        };
        let (NeedAnswer::Present | NeedAnswer::Installed) = *answer else {
            return;
        };
        if self.waits(module)
            || self.provided.contains_key(&module)
            || !cx.settings.languages[module]
        {
            return;
        }
        let entry = registry::entry(module, &cx.settings.servers);
        self.provide_command(module, Err(entry), fx);
    }
}

/// Потоки в трассе: подготовка команды сервера и чтение работающего сервера.
const PROVIDE_THREAD: &str = "сервер языка";
const SERVER_THREAD: &str = "языковой сервер";

/// Имя срока в трассе.
const PAUSE_DEADLINE: &str = "пауза набора";

impl crate::app::Component for Servers {
    const PART: crate::app::Part = crate::app::Part::Servers;
    type Msg = ServersMsg;
    type Answer = ServersAnswer;

    fn handle(&mut self, msg: ServersMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        let was = self.activity();
        match msg {
            ServersMsg::Ask {
                question,
                scan,
                asker,
                fresh,
            } => self.asked(*question, scan, (asker, fresh), cx, fx),
            ServersMsg::Answered(ticket, answer) => {
                self.need_answered(ticket, answer, cx, fx);
            }
            ServersMsg::Provided { module, command } => self.on_provided(module, command, cx, fx),
            ServersMsg::Reply { id, message } => self.reply(id, message, cx, fx),
            ServersMsg::Stopped { id } => self.on_stopped(id, cx, fx),
        }
        self.heard(cx, fx);
        self.settle(fx);
        self.rest(was, fx);
    }

    /// Копии текстов: новый или правленый текст - серверу, новый - сервер его языка готовится;
    /// закрытый - серверы забывают его и читают файл с диска, вопрос о нём снят; проект,
    /// настройки и повтор после сброса - серверы языков копий; перемены на диске - ответы о
    /// них устарели; сменилось, чем заняты серверы, - подпись в строке статуса; сброшенный
    /// `Need` на вопросы о серверах не ответит.
    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx, fx: &mut Fx<Self>) {
        let was = self.activity();
        if let Fact::Reset(part) = fact {
            self.forget_asks(*part);
        }
        self.settle(fx);
        let mut synced = Vec::new();
        match fact {
            Fact::Opened(doc) => {
                self.held(doc, None);
                synced.push(doc.path.clone());
                if let Some(language) = doc.parsed_as() {
                    self.prepare(language, cx, fx);
                }
            }
            Fact::Edited { doc, changes } => {
                self.held(doc, Some(changes));
                synced.push(doc.path.clone());
            }
            Fact::Closed { path, .. } => {
                self.close_file(path);
                self.unserved(fx);
            }
            Fact::Saved { path, clean, .. } => {
                if let Some(held) = self.docs.get_mut(path) {
                    held.mark(!clean);
                }
                return;
            }
            Fact::Resynced(state) => {
                synced = self.resynced(state);
                self.prepare_all(cx, fx);
            }
            Fact::Configured(settings, diff) => self.configured(settings, diff.languages, cx, fx),
            Fact::ProjectOpened(root) => self.project(root, cx, fx),
            Fact::DiskChanged(batch, lost) => {
                let all = *lost || batch.git();
                self.stale((!all).then_some(&batch.foreign[..]));
            }
            Fact::Resync => self.stale(None),
            Fact::Reset(part) => self.needing.forget(*part),
            // Проект закрывается (C9 шаг 14): серверы его останавливаются. Сервер живёт, пока
            // открыт проект: закрытие последней вкладки языка его не останавливает.
            Fact::ProjectClosing => {
                self.services.clear();
                self.deferred_start.clear();
                self.root = None;
            }
            _ => {}
        }
        for path in synced {
            if self.sync(&path, Some(cx.now)) {
                self.release(&path, fx);
            }
        }
        self.heard(cx, fx);
        self.settle(fx);
        self.rest(was, fx);
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, part: crate::app::Part) -> bool {
        self.needing.waits_on(part)
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    /// Ближайшая пауза набора, после которой текст уходит серверу.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        (self.due.values().min()).map(|&at| (at, PAUSE_DEADLINE))
    }

    /// Пауза набора кончилась: текст - серверу, вопросы о токенах, структуре и подсказках в
    /// коде.
    fn on_deadline(&mut self, now: Instant, _: &mut Cx, fx: &mut Fx<Self>) {
        let ripe: Vec<PathBuf> = (self.due.iter())
            .filter(|&(_, &at)| at <= now)
            .map(|(path, _)| path.clone())
            .collect();
        for path in ripe {
            self.due.remove(&path);
            if self.sync(&path, None) {
                self.release(&path, fx);
            }
        }
        self.settle(fx);
    }

    /// Процессы серверов закрываются, вопросы, паузы набора, подготовка и вопросы `Need`
    /// забываются, копии текстов - тоже (`Resynced` вернёт их и запустит серверы снова);
    /// готовые команды остаются.
    fn reset_after_panic(&mut self) {
        self.services.clear();
        self.providing.clear();
        (self.indexed, self.root) = (None, None);
        self.askers.clear();
        self.freshers.clear();
        self.waiting.clear();
        (self.deferred, self.wanted) = (None, None);
        self.due.clear();
        self.docs.clear();
        self.needing = Default::default();
    }
}

/// Отказ `why` спросившему; право второго ответа брошено: спросивший снимает его билет по
/// отказу (два ответа одного обработчика упавший на первом не примет).
fn refuse(
    (asker, _abandoned): (Asker<Servers>, Option<Asker<Servers>>),
    why: Why,
    fx: &mut Fx<Servers>,
) {
    fx.answer(asker, ServersAnswer::Refused(why));
}

/// Вид вопроса, ответа на который ждут.
fn asked_kind(asked: &PendingRequest) -> Option<std::mem::Discriminant<Kind>> {
    let kind = match asked {
        PendingRequest::Signature(..) => Kind::Signature(Call::Moved),
        PendingRequest::Fixes(..) => Kind::Fixes(Vec::new()),
        PendingRequest::Info(_, _, word) => Kind::Info(*word),
        PendingRequest::Complete(..) => Kind::Complete,
        PendingRequest::Target(_, _, word) => Kind::Target(*word),
        _ => return None,
    };

    Some(std::mem::discriminant(&kind))
}
