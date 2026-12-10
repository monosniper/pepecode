//! Запуск и остановка языковых серверов: команда языка, прогрев, перезапуск после смены
//! настроек, закрытие файлов и простаивающих серверов.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use lsp_types::{
    DidCloseTextDocumentParams, TextDocumentIdentifier, notification::DidCloseTextDocument,
};

use super::{PendingRequest, Places, SHORT_LIFE, Service, Spot};
use crate::chrome::status::BackgroundWork;
use crate::lsp::{self};
use pepe_core::Cursor;

impl crate::lsp::language_servers::Servers {
    /// Правка открытого файла `file` уйдёт серверу после паузы набора, к `at`.
    pub(crate) fn send_later(&mut self, file: PathBuf, at: Instant) {
        self.due.insert(file, at);
    }

    /// Сервер модуля `module` готовится или ждёт Ctrl+B: открытие файла его не запускает.
    pub(crate) fn waits(&self, module: usize) -> bool {
        self.providing.contains(&module) || self.deferred_start.contains(&module)
    }

    /// Готовая команда сервера модуля `module`.
    pub(crate) fn command(&self, module: usize) -> Option<lsp::Program> {
        self.provided.get(&module).cloned()
    }

    /// Сервер модуля `module` готовится в фоне.
    pub(crate) fn providing(&mut self, module: usize) {
        self.providing.insert(module);
    }

    /// Команда сервера модуля `module` готова (`Ok`) либо его не удалось поставить; `true` -
    /// больше ничего не готовится.
    pub(crate) fn provided(&mut self, module: usize, command: Result<&lsp::Program, ()>) -> bool {
        self.providing.remove(&module);
        match command {
            Ok(command) => {
                self.provided.insert(module, command.clone());
            }
            Err(()) => {
                self.deferred_start.insert(module);
                self.deferred_places = None;
            }
        }

        self.providing.is_empty()
    }

    /// Вопрос о местах, заданный до готовности сервера, о файле `file`.
    pub(crate) fn take_deferred_places(
        &mut self,
        file: Option<&Path>,
    ) -> Option<(Places, Spot, Cursor, (PathBuf, u64))> {
        (self.deferred_places).take_if(|(.., (asked, _))| file.is_some_and(|file| file == asked))
    }

    /// Сервер с командой `command` запущен.
    pub(crate) fn runs(&self, command: &[std::ffi::OsString]) -> bool {
        self.services.contains_key(command)
    }

    /// Запущен сервер `service` командой `command`.
    pub(crate) fn started(&mut self, command: lsp::Program, service: Service) {
        self.services.insert(command, service);
    }

    /// Сервер с номером запуска `id` завершился: он забыт; его команда и долго ли он работал.
    pub(crate) fn stopped(&mut self, id: u64) -> Option<(lsp::Program, bool)> {
        let command = (self.services.iter())
            .find(|(_, service)| service.server.id == id)
            .map(|(command, _)| command.clone())?;
        let service = self.services.remove(&command);
        let lived = service.is_some_and(|service| service.started.elapsed() >= SHORT_LIFE);

        Some((command, lived))
    }

    /// Останавливает серверы, не нужные ни одному из включённых языков `languages`; номера
    /// запуска остановленных.
    pub(crate) fn retire(&mut self, languages: &[bool]) -> Vec<u64> {
        let provided = &self.provided;
        let mut retired = Vec::new();
        self.services.retain(|command, service| {
            let kept =
                (provided.iter()).any(|(&module, kept)| languages[module] && kept == command);
            if !kept {
                retired.push(service.server.id);
            }

            kept
        });

        retired
    }

    /// Проект сменился: серверы прежнего проекта останавливаются.
    pub(crate) fn stop_all(&mut self) {
        self.services.clear();
        self.deferred_start.clear();
    }

    /// Вкладка файла закрыта или файл переименован: серверы забывают свой текст файла и
    /// читают его с диска, вопрос о нём отменяется.
    pub(crate) fn close_file(&mut self, file: &Path) {
        for service in self.services.values_mut() {
            if service.opened.remove(file).is_some() {
                let params = DidCloseTextDocumentParams {
                    text_document: TextDocumentIdentifier::new(lsp::uri(file)),
                };
                (service.server).notify::<DidCloseTextDocument>(params, None);
            }
            service.wanted.take_if(|question| question.file == file);
        }
    }

    /// Что серверы делают для подписи в строке статуса: индексация проекта либо вопрос ждёт
    /// ответа.
    pub(crate) fn activity(&self) -> Option<BackgroundWork> {
        let waiting = |service: &Service| {
            let places = |asked| matches!(asked, &PendingRequest::Places(..));

            service.wanted.is_some() || service.asked.values().any(places)
        };
        let services = || self.services.values();
        if services().any(Service::scanning) {
            Some(BackgroundWork::Indexing)
        } else if services().any(waiting) {
            Some(BackgroundWork::Defining)
        } else if services().any(|service| service.indexing.busy()) {
            Some(BackgroundWork::Referencing)
        } else {
            None
        }
    }

    /// Сервер с номером запуска `id` и его команда.
    pub(super) fn by_id(&mut self, id: u64) -> Option<(lsp::Program, &mut Service)> {
        (self.services.iter_mut())
            .find(|(_, service)| service.server.id == id)
            .map(|(command, service)| (command.clone(), service))
    }

    /// Доля проиндексированного `done` (`busy` - индексация идёт); `true` - подпись сменилась.
    pub(crate) fn note_indexed(&mut self, done: Option<u64>, busy: bool) -> bool {
        let indexed = done.or(self.indexed).filter(|_| busy);

        std::mem::replace(&mut self.indexed, indexed) != indexed
    }

    /// Сервер с командой `command` не начал работу: он остановлен и ждёт Ctrl+B.
    pub(crate) fn refused(&mut self, command: &lsp::Program) {
        self.services.remove(command);
        self.defer_start(command);
    }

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
    pub(crate) fn defer_start(&mut self, command: &lsp::Program) {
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
    use crate::app::Event;
    use crate::app::LspEvent;
    use crate::lang::syntax::Language;
    use serde_json::json;
    use std::time::Duration;

    #[test]
    fn server_that_stops_at_once_waits_for_ctrl_b() {
        let (mut app, events) = crate::app::tests::with_tab("stops.php", "<?php\n");
        app.parts.files.open_project(std::env::temp_dir());
        let php = Language::Php.module();
        let command: lsp::Program = vec!["true".into()];
        app.parts.lsp.provided.insert(php, command.clone());
        app.prepare_server(Language::Php);
        let id = app.parts.lsp.services[&command].server.id;
        while !matches!(events.recv_timeout(Duration::from_secs(10)), Ok(Event::Lsp(LspEvent::Stopped(stopped))) if stopped == id)
        {
        }
        app.stopped(id);
        app.prepare_server(Language::Php);
        assert!(app.parts.lsp.services.is_empty());
        app.define(Places::Definition, None);
        assert!(app.parts.lsp.services.contains_key(&command));
    }

    #[test]
    fn server_refusing_to_start_waits_for_ctrl_b() {
        let (mut app, _events) = crate::app::tests::with_tab("refuses.php", "<?php\n");
        app.parts.files.open_project(std::env::temp_dir());
        let php = Language::Php.module();
        let command: lsp::Program = vec!["cat".into()];
        app.parts.lsp.provided.insert(php, command.clone());
        app.prepare_server(Language::Php);
        let service = &app.parts.lsp.services[&command];
        let (id, &asked) = (service.server.id, service.asked.keys().next().unwrap());
        app.server_replied(id, json!({"id": asked, "error": {"message": "нет"}}));
        assert!(app.parts.lsp.deferred_start.contains(&php));
        app.prepare_server(Language::Php);
        assert!(app.parts.lsp.services.is_empty());
        app.define(Places::Definition, None);
        assert!(app.parts.lsp.services.contains_key(&command));
    }

    #[test]
    fn failed_preparation_waits_for_ctrl_b() {
        let (mut app, _events) = crate::app::tests::with_tab("failed.php", "<?php\n");
        app.parts.files.open_project(std::env::temp_dir());
        let php = Language::Php.module();
        // Своя команда: подготовка ничего не ставит.
        app.parts
            .chrome
            .tune(|settings| settings.servers[php].command = "true".into());
        app.provided(php, Err("нет сети".into()));
        app.prepare_server(Language::Php);
        assert!(app.parts.lsp.providing.is_empty());
        app.define(Places::Definition, None);
        assert!(app.parts.lsp.providing.contains(&php));
    }
}
