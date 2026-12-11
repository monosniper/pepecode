//! Маршрутизация к языковым серверам: текст вкладок, запуск и остановка, ответы.

use crate::app::Part;
use crate::chrome::busy::msg::BusyMsg;
use crate::chrome::notice::msg::NoticeMsg;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::Instant,
};

use lsp_types::request::Initialize;
use serde_json::Value;

use crate::{
    app::{App, Event, LspEvent, command},
    chrome::status::BackgroundWork,
    frame::derive,
    lang::{parse::msg::ParseMsg, syntax::Language},
    lsp,
    lsp::{
        Server,
        language_servers::{
            Indexing, PendingRequest, Service,
            replies::{Answer, Reply},
        },
    },
    text::{Phrase, Text, t},
};

impl App {
    /// Открыт файл языка `language`: его языковой сервер по записи реестра готовится в фоновом
    /// потоке (находится или ставится) и запускается; команда приходит событием `CommandReady`.
    /// Языку без проекта, выключенному и уже готовому ничего не нужно. Сервер, который ставит
    /// редактор, готовится по ответу `Need` (окошко нехватки, согласие на установку).
    pub(crate) fn prepare_server(&mut self, language: Language) {
        let module = language.module();
        if !self.parts.files.has_project()
            || !self.parts.config.settings().languages[module]
            || self.parts.lsp.waits(module)
        {
            return;
        }
        if let Some(command) = self.parts.lsp.command(module) {
            return self.serve(&command, module);
        }
        let entry = lsp::registry::entry(module, &self.parts.config.settings().servers);
        if (entry.as_ref()).is_some_and(|entry| entry.install != lsp::registry::Install::Nothing) {
            return self.within(|parts| &mut parts.lsp, |lsp, fx| lsp.need(language, fx));
        }
        self.parts.lsp.providing(module);
        let proxy = self.proxy.clone();
        let by = crate::app::ask::by(Part::Servers);
        self.send(BusyMsg::Begin {
            work: BackgroundWork::Providing,
            by,
        });
        proxy.spawn(move || {
            let command = entry
                .map(|entry| lsp::registry::provide(&entry))
                .transpose();

            Event::Lsp(LspEvent::CommandReady(module, command))
        });
    }

    /// Команда языкового сервера модуля `module` готова либо сервер не удалось поставить.
    pub(crate) fn provided(
        &mut self,
        module: usize,
        command: Result<Option<lsp::Program>, String>,
    ) {
        let command = command.map(Option::unwrap_or_default);
        if self
            .parts
            .lsp
            .provided(module, command.as_ref().map_err(|_| ()))
        {
            let (work, by) = (
                BackgroundWork::Providing,
                crate::app::ask::by(Part::Servers),
            );
            self.send(BusyMsg::Set {
                work,
                on: false,
                by,
            });
        }
        match command {
            Ok(command) => {
                self.serve(&command, module);
                // Вопрос, заданный до готовности сервера, задаётся, если тот же файл ещё показан;
                // после правки - о месте курсора.
                let shown = (self.parts.texts.shown())
                    .map(|editor| (editor.buffer().path(), editor.buffer().revision()));
                let wish = self
                    .parts
                    .lsp
                    .take_deferred_places(shown.map(|(path, _)| path));
                if let Some((method, at, from, (_, revision))) = wish {
                    match shown.is_some_and(|(_, now)| now == revision) {
                        true => self.define_at(method, at, from),
                        false => self.define(method, at),
                    }
                }
                self.redraw();
            }
            Err(error) => {
                self.send(NoticeMsg::Fail(error));
            }
        }
    }

    /// Запускает языковой сервер командой `command`, если он не запущен; пустая команда -
    /// сервера у языка нет.
    pub(crate) fn serve(&mut self, command: &[std::ffi::OsString], module: usize) {
        if command.is_empty()
            || self.parts.lsp.runs(command)
            || !self.parts.config.settings().languages[module]
        {
            return;
        }
        let root = self.parts.files.tree().root();
        // В окне просмотра открыт чужой код: настройки сервера для него - из записи реестра.
        let options = (self.parts.review.base())
            .and(lsp::registry::entry(
                module,
                &self.parts.config.settings().servers,
            ))
            .and_then(|entry| entry.review);
        log!("запуск языкового сервера: {}", lsp::shown(command));
        let proxy = self.proxy.map(|(id, message)| match message {
            Some(message) => Event::Lsp(LspEvent::Reply(id, message)),
            None => Event::Lsp(LspEvent::Stopped(id)),
        });
        match Server::start(command, root, proxy) {
            Ok(mut server) => {
                let id = server.request::<Initialize>(lsp::initialize::params(root, options));
                let service = Service {
                    server,
                    ready: false,
                    asked: HashMap::from([(id, PendingRequest::Start)]),
                    opened: HashMap::new(),
                    wanted: None,
                    indexing: Indexing::default(),
                    legend: Vec::new(),
                    abilities: Default::default(),
                    started: Instant::now(),
                };
                self.parts.lsp.started(command.to_vec(), service);
            }
            Err(error) => self.send(NoticeMsg::Fail(error)),
        }
    }

    /// Языковой сервер с номером запуска `id` завершился: проработавший долго запускается
    /// заново, упавший сразу ждёт вопроса о местах (Ctrl+B).
    pub(crate) fn stopped(&mut self, id: u64) {
        let Some((command, lived)) = self.parts.lsp.stopped(id) else {
            return;
        };
        // Ошибки остановленного сервера уже никто не обновит.
        self.forget_server_state(id);
        self.rest();
        match lived {
            true => {
                self.start_servers_for_open_tabs();
                self.send(NoticeMsg::Show(t(Text::ServerRestarted).into()));
            }
            false => {
                self.parts.lsp.defer_start(&command);
                let key = self.painter.key(pepe_ui::keys::Act::CodeDefinition);
                let failure = Phrase::ServerRestartsBy {
                    failure: &t(Text::ServerStopped),
                    key: &key,
                };
                self.send(NoticeMsg::Fail(failure.to_string()));
            }
        }
    }

    /// Запускает серверы языков открытых вкладок, которые ещё не запущены.
    pub(crate) fn start_servers_for_open_tabs(&mut self) {
        let open: HashSet<_> = (0..self.parts.panes.len())
            .filter_map(|index| derive::language(&self.parts, index))
            .collect();
        open.into_iter()
            .for_each(|language| self.prepare_server(language));
    }

    /// Останавливает серверы, которые не нужны ни одному из включённых языков `languages`;
    /// `true` - что-то остановлено.
    pub(crate) fn stop_unneeded(&mut self, languages: &[bool]) -> bool {
        let retired = self.parts.lsp.retire(languages);
        let any = !retired.is_empty();
        retired
            .into_iter()
            .for_each(|id| self.forget_server_state(id));
        self.rest();

        any
    }

    /// Забывает ошибки сервера с номером запуска `id` и вопросы об интерфейсах без ответа:
    /// их зададут снова.
    pub(crate) fn forget_server_state(&mut self, id: u64) {
        self.parts.nav.forget_server();
        let files = self.parts.diag.forget_server(id);
        self.remerge_many(files.keys().map(PathBuf::as_path));
    }

    /// Проект сменился: серверы прежнего проекта останавливаются, их ошибки забываются.
    pub(crate) fn stop_servers(&mut self) {
        self.parts.lsp.stop_all();
        self.parts.nav.unserve_all();
        self.parts.diag.unserve_all();
        self.remerge_all();
        self.rest();
    }

    /// Подпись в строке статуса о серверах: идёт индексация проекта либо вопрос ждёт ответа.
    pub(crate) fn rest(&mut self) {
        let now = self.parts.lsp.activity();
        for work in [
            BackgroundWork::Defining,
            BackgroundWork::Indexing,
            BackgroundWork::Referencing,
        ] {
            let on = now == Some(work);
            if self.parts.busy.has(work) != on {
                let by = crate::app::ask::by(Part::Servers);
                self.send(BusyMsg::Set { work, on, by });
            }
        }
        self.redraw();
    }
}

impl App {
    /// Сообщение языкового сервера с номером запуска `id`: разобранный ответ - его месту.
    pub(crate) fn server_replied(&mut self, id: u64, message: Value) {
        let reply = command!(self.lsp, |lsp, fx| match lsp.reply(id, message, fx) {
            // Семантические токены - тексту разбора.
            Some(Reply::Answer(Answer::Tokens(file, revision, tokens))) => {
                fx.to(ParseMsg::Tokens(file, revision, tokens));
                None
            }
            other => other,
        });
        match reply.flatten() {
            Some(Reply::Diagnostics(params)) => self.diagnosed(id, params),
            Some(Reply::Progress) => self.redraw(),
            Some(Reply::Rested(ready)) => {
                self.rest();
                if ready {
                    self.resolve_tabs();
                }
            }
            Some(Reply::Answer(answer)) => self.answered(answer),
            None => {}
        }
    }

    /// Ответ сервера на запрос редактора - тому, кто спрашивал.
    fn answered(&mut self, answer: Answer) {
        match answer {
            // Открытые файлы уходят серверу сразу: он присылает их ошибки.
            Answer::Started => {
                let served = command!(self.lsp, |lsp, _| lsp.serve_open()).unwrap_or_default();
                let served: Vec<usize> = (served.iter())
                    .filter_map(|path| self.parts.panes.index_of(path))
                    .collect();
                served.into_iter().for_each(|index| self.ask_inlays(index));
            }
            Answer::Tokens(..) => {}
            Answer::Refused(failure) => {
                self.rest();
                let key = self.painter.key(pepe_ui::keys::Act::CodeDefinition);
                let failure = Phrase::ServerRestartsBy {
                    failure: &failure,
                    key: &key,
                };
                self.send(NoticeMsg::Fail(failure.to_string()));
            }
            // Ответ на вопрос по билету ушёл спросившему; здесь - лишь свежий после ответа из
            // кэша, на который уже ответили.
            Answer::Target(..) | Answer::Info(..) | Answer::Signature(..) => {}
            Answer::Completed(file, revision, items) => self.completed(file, revision, items),
            Answer::Symbols(file, revision, symbols) => {
                self.answered_symbols(file, revision, symbols);
            }
            Answer::Fixes(asked, actions) => self.answered_fixes(asked, actions),
            Answer::Resolved(file, revision, action) => {
                self.resolved(file, revision, action.map(|action| *action));
            }
            Answer::Inlays(asked, hints) => self.inlays_arrived(asked, hints),
            Answer::Hierarchy(step, result) => self.answered_hierarchy(step, result),
            Answer::Places(asked, how, answer) => self.answered_places(asked, how, answer),
        }
    }
}
