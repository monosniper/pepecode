//! Маршрутизация к языковым серверам: текст вкладок, запуск и остановка, ответы.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Instant,
};

use lsp_types::request::Initialize;
use serde_json::Value;

use crate::{
    app::{App, Event, LspEvent, command},
    chrome::status::BackgroundWork,
    lang::syntax::Language,
    lsp,
    lsp::{
        Server,
        language_servers::{
            Indexing, PendingRequest, Service, TYPING,
            questions::{ask_symbols, ask_tokens},
            replies::{Answer, Reply},
            sync::send_text,
        },
    },
    text::{Phrase, Text, t},
};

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
                self.lsp.send_later(file, Instant::now() + TYPING);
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
    pub(crate) fn send_after_pause(&mut self, path: &Path) {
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
}

impl App {
    /// Открыт файл языка `language`: его языковой сервер по записи реестра готовится в фоновом
    /// потоке (находится или ставится) и запускается; команда приходит событием `CommandReady`.
    /// Языку без проекта, выключенному и уже готовому ничего не нужно. Сервер, которого нет,
    /// ставится только с согласия в окошке нехватки (`server_ready`).
    pub(crate) fn prepare_server(&mut self, language: Language) {
        let module = language.module();
        if !self.files.has_project()
            || !self.chrome.settings().languages[module]
            || self.lsp.waits(module)
        {
            return;
        }
        if let Some(command) = self.lsp.command(module) {
            return self.serve(&command, module);
        }
        let entry = lsp::registry::entry(module, &self.chrome.settings().servers);
        if entry.is_some() && !self.server_ready(language) {
            return;
        }
        self.lsp.providing(module);
        let proxy = self.proxy.clone();
        self.begin(BackgroundWork::Providing);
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
        if self.lsp.provided(module, command.as_ref().map_err(|_| ())) {
            self.busy.set(BackgroundWork::Providing, false);
        }
        match command {
            Ok(command) => {
                self.serve(&command, module);
                // Вопрос, заданный до готовности сервера, задаётся, если тот же файл ещё показан;
                // после правки - о месте курсора.
                let shown = (self.tabs.get(self.tabs.active()))
                    .map(|editor| (editor.buffer().path(), editor.buffer().revision()));
                let wish = self.lsp.take_deferred_places(shown.map(|(path, _)| path));
                if let Some((method, at, from, (_, revision))) = wish {
                    match shown.is_some_and(|(_, now)| now == revision) {
                        true => self.define_at(method, at, from),
                        false => self.define(method, at),
                    }
                }
                self.redraw();
            }
            Err(error) => {
                self.fail(error);
            }
        }
    }

    /// Запускает языковой сервер командой `command`, если он не запущен; пустая команда -
    /// сервера у языка нет.
    pub(crate) fn serve(&mut self, command: &[std::ffi::OsString], module: usize) {
        if command.is_empty() || self.lsp.runs(command) || !self.chrome.settings().languages[module]
        {
            return;
        }
        let root = self.files.tree().root();
        // В окне просмотра открыт чужой код: настройки сервера для него - из записи реестра.
        let options = (self.review.base())
            .and(lsp::registry::entry(
                module,
                &self.chrome.settings().servers,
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
                self.lsp.started(command.to_vec(), service);
            }
            Err(error) => self.fail(error),
        }
    }

    /// Языковой сервер с номером запуска `id` завершился: проработавший долго запускается
    /// заново, упавший сразу ждёт вопроса о местах (Ctrl+B).
    pub(crate) fn stopped(&mut self, id: u64) {
        let Some((command, lived)) = self.lsp.stopped(id) else {
            return;
        };
        // Ошибки остановленного сервера уже никто не обновит.
        self.forget_server_state(id);
        self.rest();
        match lived {
            true => {
                self.start_servers_for_open_tabs();
                self.show_notice(t(Text::ServerRestarted).into());
            }
            false => {
                self.lsp.defer_start(&command);
                let key = self.painter.key(pepe_ui::keys::Act::CodeDefinition);
                let failure = Phrase::ServerRestartsBy {
                    failure: &t(Text::ServerStopped),
                    key: &key,
                };
                self.fail(failure.to_string());
            }
        }
    }

    /// Запускает серверы языков открытых вкладок, которые ещё не запущены.
    pub(crate) fn start_servers_for_open_tabs(&mut self) {
        let open: HashSet<_> = (0..self.tabs.len())
            .filter_map(|index| self.language(index))
            .collect();
        open.into_iter()
            .for_each(|language| self.prepare_server(language));
    }

    /// Останавливает серверы, которые не нужны ни одному из включённых языков `languages`;
    /// `true` - что-то остановлено.
    pub(crate) fn stop_unneeded(&mut self, languages: &[bool]) -> bool {
        let retired = self.lsp.retire(languages);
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
        let files = self.lang.forget_server(id);
        self.remerge_many(files.keys().map(PathBuf::as_path));
    }

    /// Проект сменился: серверы прежнего проекта останавливаются, их ошибки забываются.
    pub(crate) fn stop_servers(&mut self) {
        self.lsp.stop_all();
        self.lang.unserve_all();
        self.remerge_all();
        self.rest();
    }

    /// Вкладка файла закрыта или файл переименован: серверы забывают свой текст файла
    /// и читают его с диска, вопрос о нём отменяется.
    pub(crate) fn forget_file(&mut self, file: &Path) {
        self.lsp.close_file(file);
        self.lang.unserve_file(file);
        self.remap_problems(file);
        self.lang.hide_problem_tip();
        self.rest();
    }

    /// Подпись в строке статуса о серверах: идёт индексация проекта либо вопрос ждёт ответа.
    pub(crate) fn rest(&mut self) {
        let now = self.lsp.activity();
        for work in [
            BackgroundWork::Defining,
            BackgroundWork::Indexing,
            BackgroundWork::Referencing,
        ] {
            self.busy.set(work, now == Some(work));
        }
        self.redraw();
    }
}

impl App {
    /// Сообщение языкового сервера с номером запуска `id`: разобранный ответ - его месту.
    pub(crate) fn server_replied(&mut self, id: u64, message: Value) {
        match command!(self.lsp, |lsp, _| lsp.reply(id, message)).flatten() {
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
            Answer::Started => (0..self.tabs.len()).for_each(|index| self.sync_server(index)),
            Answer::Refused(failure) => {
                self.rest();
                let key = self.painter.key(pepe_ui::keys::Act::CodeDefinition);
                let failure = Phrase::ServerRestartsBy {
                    failure: &failure,
                    key: &key,
                };
                self.fail(failure.to_string());
            }
            Answer::Target(file, revision, word, found) => {
                self.answered_hover(file, revision, word, found);
            }
            Answer::Completed(file, revision, items) => self.completed(file, revision, items),
            Answer::Info(asked, hover) => self.answered_info(asked, hover),
            Answer::Tokens(file, revision, tokens) => self.tokens_arrived(file, revision, tokens),
            Answer::Symbols(file, revision, symbols) => {
                self.answered_symbols(file, revision, symbols);
            }
            Answer::Fixes(asked, actions) => self.answered_fixes(asked, actions),
            Answer::Resolved(file, revision, action) => {
                self.resolved(file, revision, action.map(|action| *action));
            }
            Answer::Inlays(asked, hints) => self.inlays_arrived(asked, hints),
            Answer::Signature(asked, help) => self.answered_signature(asked, help),
            Answer::Hierarchy(step, result) => self.answered_hierarchy(step, result),
            Answer::Places(asked, how, answer) => self.answered_places(asked, how, answer),
        }
    }
}
