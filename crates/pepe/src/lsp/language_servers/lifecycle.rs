//! Запуск и остановка языковых серверов: команда языка, прогрев, перезапуск после смены
//! настроек, закрытие файлов и простаивающих серверов.

use crate::app::LspEvent;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Instant,
};

use lsp_types::{
    DidCloseTextDocumentParams, TextDocumentIdentifier, notification::DidCloseTextDocument,
    request::Initialize,
};

use super::{Indexing, PendingRequest, SHORT_LIFE, Service};
use crate::text::{Phrase, Text, t};
use crate::{
    app::{App, Event},
    chrome::status::BackgroundWork,
};
use crate::{
    lang::syntax::Language,
    lsp::{self, Server},
};

impl App {
    /// Открыт файл языка `language`: его языковой сервер по записи реестра готовится в фоновом
    /// потоке (находится или ставится) и запускается; команда приходит событием `CommandReady`.
    /// Языку без проекта, выключенному и уже готовому ничего не нужно. Сервер, которого нет,
    /// ставится только с согласия в окошке нехватки (`server_ready`).
    pub(crate) fn prepare_server(&mut self, language: Language) {
        let module = language.module();
        if !self.files.has_project()
            || !self.chrome.settings().languages[module]
            || self.lsp.providing.contains(&module)
            || self.lsp.deferred_start.contains(&module)
        {
            return;
        }
        if let Some(command) = self.lsp.provided.get(&module).cloned() {
            return self.serve(&command, module);
        }
        let entry = lsp::registry::entry(module, &self.chrome.settings().servers);
        if entry.is_some() && !self.server_ready(language) {
            return;
        }
        self.lsp.providing.insert(module);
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
        self.lsp.providing.remove(&module);
        if self.lsp.providing.is_empty() {
            self.busy.set(BackgroundWork::Providing, false);
        }
        match command {
            Ok(command) => {
                let command = command.unwrap_or_default();
                self.lsp.provided.insert(module, command.clone());
                self.serve(&command, module);
                // Вопрос, заданный до готовности сервера, задаётся, если тот же файл ещё показан;
                // после правки - о месте курсора.
                let shown = (self.tabs.get(self.tabs.active()))
                    .map(|editor| (editor.buffer().path(), editor.buffer().revision()));
                let wish = (self.lsp.deferred_places)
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
                self.lsp.deferred_start.insert(module);
                self.lsp.deferred_places = None;
                self.fail(error);
            }
        }
    }

    /// Запускает языковой сервер командой `command`, если он не запущен; пустая команда -
    /// сервера у языка нет.
    pub(crate) fn serve(&mut self, command: &[std::ffi::OsString], module: usize) {
        if command.is_empty()
            || self.lsp.services.contains_key(command)
            || !self.chrome.settings().languages[module]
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
                self.lsp.services.insert(command.to_vec(), service);
            }
            Err(error) => self.fail(error),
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
        retired
            .into_iter()
            .for_each(|id| self.forget_server_state(id));
        self.rest();

        any
    }

    /// Забывает ошибки сервера с номером запуска `id` и вопросы об интерфейсах без ответа:
    /// их зададут снова.
    fn forget_server_state(&mut self, id: u64) {
        let files = self.lang.forget_server(id);
        self.remerge_many(files.keys().map(PathBuf::as_path));
    }

    /// Проект сменился: серверы прежнего проекта останавливаются, их ошибки забываются.
    pub(crate) fn stop_servers(&mut self) {
        self.lsp.services.clear();
        self.lsp.deferred_start.clear();
        self.lang.unserve_all();
        self.remerge_all();
        self.rest();
    }

    /// Вкладка файла закрыта или файл переименован: серверы забывают свой текст файла
    /// и читают его с диска, вопрос о нём отменяется.
    pub(crate) fn forget_file(&mut self, file: &Path) {
        for service in self.lsp.services.values_mut() {
            if service.opened.remove(file).is_some() {
                let params = DidCloseTextDocumentParams {
                    text_document: TextDocumentIdentifier::new(lsp::uri(file)),
                };
                (service.server).notify::<DidCloseTextDocument>(params, None);
            }
            service.wanted.take_if(|question| question.file == file);
        }
        self.lang.unserve_file(file);
        self.remap_problems(file);
        self.lang.hide_problem_tip();
        self.rest();
    }

    /// Подпись в строке статуса о серверах: идёт индексация проекта либо вопрос ждёт ответа.
    pub(crate) fn rest(&mut self) {
        let waiting = |service: &Service| {
            let places = |asked| matches!(asked, &PendingRequest::Places(..));

            service.wanted.is_some() || service.asked.values().any(places)
        };
        let services = || self.lsp.services.values();
        let now = if services().any(Service::scanning) {
            Some(BackgroundWork::Indexing)
        } else if services().any(waiting) {
            Some(BackgroundWork::Defining)
        } else if services().any(|service| service.indexing.busy()) {
            Some(BackgroundWork::Referencing)
        } else {
            None
        };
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

impl crate::lsp::language_servers::Servers {
    /// Изменились на диске файлы `files` (`None` - что угодно): ответы серверов о них и о
    /// проекте устаревают.
    pub(crate) fn stale(&mut self, files: Option<&[PathBuf]>) {
        for service in self.services.values_mut() {
            match files {
                Some(files) => (files.iter()).for_each(|file| service.server.stale(Some(file))),
                None => service.server.stale(None),
            }
        }
    }

    /// Модули языков сервера `command` ждут Ctrl+B: открытие файла его не запускает.
    pub(super) fn defer_start(&mut self, command: &lsp::Program) {
        let modules = (self.provided.iter())
            .filter(|(_, provided)| *provided == command)
            .map(|(&module, _)| module);
        self.deferred_start.extend(modules.collect::<Vec<_>>());
    }
}

#[cfg(test)]
mod tests {
    use super::super::Places;
    use super::*;
    use serde_json::json;
    use std::time::Duration;

    #[test]
    fn server_that_stops_at_once_waits_for_ctrl_b() {
        let (mut app, events) = crate::app::tests::with_tab("stops.php", "<?php\n");
        app.files.open_project(std::env::temp_dir());
        let php = Language::Php.module();
        let command: lsp::Program = vec!["true".into()];
        app.lsp.provided.insert(php, command.clone());
        app.prepare_server(Language::Php);
        let id = app.lsp.services[&command].server.id;
        while !matches!(events.recv_timeout(Duration::from_secs(10)), Ok(Event::Lsp(LspEvent::Stopped(stopped))) if stopped == id)
        {
        }
        app.stopped(id);
        app.prepare_server(Language::Php);
        assert!(app.lsp.services.is_empty());
        app.define(Places::Definition, None);
        assert!(app.lsp.services.contains_key(&command));
    }

    #[test]
    fn server_refusing_to_start_waits_for_ctrl_b() {
        let (mut app, _events) = crate::app::tests::with_tab("refuses.php", "<?php\n");
        app.files.open_project(std::env::temp_dir());
        let php = Language::Php.module();
        let command: lsp::Program = vec!["cat".into()];
        app.lsp.provided.insert(php, command.clone());
        app.prepare_server(Language::Php);
        let service = &app.lsp.services[&command];
        let (id, &asked) = (service.server.id, service.asked.keys().next().unwrap());
        app.server_replied(id, json!({"id": asked, "error": {"message": "нет"}}));
        assert!(app.lsp.deferred_start.contains(&php));
        app.prepare_server(Language::Php);
        assert!(app.lsp.services.is_empty());
        app.define(Places::Definition, None);
        assert!(app.lsp.services.contains_key(&command));
    }

    #[test]
    fn failed_preparation_waits_for_ctrl_b() {
        let (mut app, _events) = crate::app::tests::with_tab("failed.php", "<?php\n");
        app.files.open_project(std::env::temp_dir());
        let php = Language::Php.module();
        // Своя команда: подготовка ничего не ставит.
        app.chrome.settings_mut().servers[php].command = "true".into();
        app.provided(php, Err("нет сети".into()));
        app.prepare_server(Language::Php);
        assert!(app.lsp.providing.is_empty());
        app.define(Places::Definition, None);
        assert!(app.lsp.providing.contains(&php));
    }
}
