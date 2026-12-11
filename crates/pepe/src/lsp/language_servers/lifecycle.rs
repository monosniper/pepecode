//! Запуск и остановка языковых серверов: команда языка, прогрев, перезапуск после смены
//! настроек, закрытие файлов и простаивающих серверов.

use std::path::{Path, PathBuf};

use lsp_types::{
    DidCloseTextDocumentParams, TextDocumentIdentifier, notification::DidCloseTextDocument,
};
use pepe_ui::keys::Act;
use serde_json::Value;

use super::replies::{Answer, Reply};
use super::{PendingRequest, SHORT_LIFE, Servers, Service};

use crate::app::{Cx, Fx};
use crate::chrome::{
    busy::msg::{BackgroundWork, BusyMsg},
    notice::msg::NoticeMsg,
};
use crate::config::settings::Settings;
use crate::editor::texts::msg::TextsState;
use crate::lang::{diag::msg::DiagMsg, parse::msg::ParseMsg, syntax::Language};
use crate::lsp;
use crate::text::{Phrase, Text, t};

impl Servers {
    /// Окно просмотра ветки (`review`): настройки серверов для чужого кода - из записи реестра.
    pub(crate) fn new(review: bool) -> Self {
        Self {
            review,
            ..Self::default()
        }
    }

    /// Сервер языка `language` готовится, как при открытии его текста.
    #[cfg(test)]
    pub(crate) fn prepare_now(&mut self, language: Language, cx: &Cx, fx: &mut Fx<Servers>) {
        self.prepare(language, cx, fx);
    }

    /// Сообщение `message` сервера с номером запуска `id` (C9 шаг 6): ответ по билету -
    /// спросившему; сервер готов - текст копий ему; не начал работу - строка статуса;
    /// семантические токены - `Parse`.
    pub(super) fn reply(&mut self, id: u64, message: Value, cx: &Cx, fx: &mut Fx<Servers>) {
        match self.message(id, message, fx) {
            Some(Reply::Progress) => fx.redraw(),
            Some(Reply::Answer(Answer::Started)) => self.serve_open(fx),
            Some(Reply::Answer(Answer::Tokens(file, revision, tokens))) => {
                fx.to(ParseMsg::Tokens(file, revision, tokens));
            }
            Some(Reply::Answer(Answer::Refused(failure))) => {
                fx.to(NoticeMsg::Fail(restarts_by(&failure, cx)));
            }
            Some(Reply::Answer(Answer::Completed(file, revision, items))) => {
                // мост: Т9б
                fx.legacy("дополнение", move |app| {
                    app.completed(file, revision, items)
                });
            }
            // Свежий ответ после ответа из кэша, о котором спросивший не просил второго ответа.
            Some(Reply::Answer(_) | Reply::Rested(_)) | None => {}
        }
    }

    /// Серверы языков всех копий текстов запущены (C9 шаги 11, 13, 15).
    pub(super) fn prepare_all(&mut self, cx: &Cx, fx: &mut Fx<Servers>) {
        let mut languages: Vec<Language> = (self.docs.values())
            .filter_map(|held| held.doc.parsed_as())
            .collect();
        languages.sort_by_key(|language| language.module());
        languages.dedup();
        for language in languages {
            self.prepare(language, cx, fx);
        }
    }

    /// Команда сервера модуля `module` готова (`Ok`, пустая - сервера нет) или не поставилась
    /// (C9 шаг 5): знак подготовки гаснет; готова - запуск; ошибка - строка статуса, модуль
    /// ждёт Ctrl+B; вопрос о местах, ждавший команды, - спросившему.
    pub(super) fn on_provided(
        &mut self,
        module: usize,
        command: Result<Option<lsp::Program>, String>,
        cx: &Cx,
        fx: &mut Fx<Servers>,
    ) {
        if self.providing.remove(&module) {
            let (work, by) = (BackgroundWork::Providing, fx.by());
            fx.to(BusyMsg::End { work, by });
        }
        let ready = command.is_ok();
        match command.map(Option::unwrap_or_default) {
            Ok(command) => {
                self.made
                    .insert(module, cx.settings.servers[module].clone());
                self.provided.insert(module, command.clone());
                self.serve(&command, module, cx, fx);
                fx.redraw();
            }
            Err(error) => {
                self.deferred_start.insert(module);
                fx.to(NoticeMsg::Fail(error));
            }
        }
        self.provided_places(module, ready, fx);
    }

    /// Сервер с номером запуска `id` завершился (C9 шаг 11): неизвестный - ничего; его
    /// замечания забыты; проработавший долго - серверы копий запускаются снова, упавший сразу
    /// ждёт Ctrl+B.
    pub(super) fn on_stopped(&mut self, id: u64, cx: &Cx, fx: &mut Fx<Servers>) {
        let Some((command, _)) = self.by_id(id) else {
            return;
        };
        let service = self.services.remove(&command);
        let lived =
            service.is_some_and(|it| cx.now.saturating_duration_since(it.started) >= SHORT_LIFE);
        fx.to(DiagMsg::ServerGone { id });
        if lived {
            self.prepare_all(cx, fx);
            return fx.to(NoticeMsg::Show(t(Text::ServerRestarted).into()));
        }
        self.defer_start(&command);
        fx.to(NoticeMsg::Fail(restarts_by(t(Text::ServerStopped), cx)));
    }

    /// Серверы, не нужные включённым языкам, остановлены (C9 шаг 13): их замечания забыты.
    /// `true` - что-то остановлено.
    fn stop_unneeded(&mut self, languages: &[bool], fx: &mut Fx<Servers>) -> bool {
        let retired = self.retire(languages);
        for &id in &retired {
            fx.to(DiagMsg::ServerGone { id });
        }

        !retired.is_empty()
    }
}

impl Servers {
    /// Повтор текстов после сброса (C9 шаг 15): копии сверены - нет в `state` - забыть, как
    /// `Closed`; ревизия другая - разрыв; новый путь - копия. Пути, текст которых - серверам.
    pub(super) fn resynced(&mut self, state: &TextsState) -> Vec<PathBuf> {
        let gone: Vec<PathBuf> = (self.services.values())
            .flat_map(|service| service.opened.keys())
            .chain(self.docs.keys())
            .filter(|path| !state.has(path))
            .cloned()
            .collect();
        for path in gone {
            self.close_file(&path);
        }
        let mut synced = Vec::new();
        for doc in state.docs.iter() {
            let known = self.docs.get(&doc.path).map(|held| held.doc.revision);
            match known {
                None => self.held(doc, None),
                Some(known) if known != doc.revision => self.held(doc, Some(&[])),
                Some(_) => {
                    let held = self.docs.get_mut(&doc.path);
                    held.into_iter().for_each(|held| held.mark(doc.dirty));
                    continue;
                }
            }
            synced.push(doc.path.clone());
        }

        synced
    }

    /// Действуют настройки `settings` (C9 шаг 13): язык копий - по включённым языкам;
    /// сменилась команда модуля - её готовят заново; серверы, не нужные включённым языкам,
    /// остановлены; что-то из этого или `languages` (сменились языки) - серверы копий.
    pub(super) fn configured(
        &mut self,
        settings: &Settings,
        languages: bool,
        cx: &Cx,
        fx: &mut Fx<Servers>,
    ) {
        if languages {
            for held in self.docs.values_mut() {
                held.doc.language = Language::of(&held.doc.path)
                    .filter(|language| settings.languages[language.module()]);
            }
        }
        let changed = self.commands_changed(&settings.servers);
        let retired = self.stop_unneeded(&settings.languages, fx);
        if changed || retired || languages {
            self.prepare_all(cx, fx);
        }
    }

    /// Открыт проект `root` (C9 шаги 14, 15): другой корень - серверы прежнего остановлены;
    /// серверы языков копий запущены.
    pub(super) fn project(&mut self, root: &Path, cx: &Cx, fx: &mut Fx<Servers>) {
        if self.root.as_deref() != Some(root) {
            if self.root.is_some() {
                self.stop_all();
            }
            self.root = Some(root.to_owned());
        }
        self.prepare_all(cx, fx);
    }

    /// Ответы из кэша на заданные вопросы разобраны, как ответы серверов.
    pub(super) fn heard(&mut self, cx: &Cx, fx: &mut Fx<Servers>) {
        loop {
            let known: Vec<(u64, Value)> = (self.services.values_mut())
                .flat_map(|service| {
                    let id = service.server.id;
                    (service.server.take_known().into_iter()).map(move |message| (id, message))
                })
                .collect();
            if known.is_empty() {
                return;
            }
            for (id, message) in known {
                self.reply(id, message, cx, fx);
            }
        }
    }
}

/// Отказ сервера `failure` и подсказка, какой клавишей запустить его снова.
fn restarts_by(failure: &str, cx: &Cx) -> String {
    let key = cx.measure.key(Act::CodeDefinition);

    Phrase::ServerRestartsBy {
        failure: &failure,
        key: &key,
    }
    .to_string()
}

impl Servers {
    /// Останавливает серверы, не нужные ни одному из включённых языков `languages`; номера
    /// запуска остановленных.
    fn retire(&mut self, languages: &[bool]) -> Vec<u64> {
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
    fn stop_all(&mut self) {
        self.services.clear();
        self.deferred_start.clear();
    }

    /// Вкладка файла закрыта или файл переименован: серверы забывают свой текст файла и
    /// читают его с диска, вопрос о нём отменяется.
    pub(crate) fn close_file(&mut self, file: &Path) {
        self.docs.remove(file);
        self.due.remove(file);
        for service in self.services.values_mut() {
            if service.opened.remove(file).is_some() {
                let params = DidCloseTextDocumentParams {
                    text_document: TextDocumentIdentifier::new(lsp::uri(file)),
                };
                (service.server).notify::<DidCloseTextDocument>(params, None);
            }
        }
    }

    /// Что серверы делают для подписи в строке статуса: индексация проекта либо вопрос ждёт
    /// ответа.
    pub(crate) fn activity(&self) -> Option<BackgroundWork> {
        let waiting = |service: &Service| {
            let places = |asked| matches!(asked, &PendingRequest::Places(..));

            service.asked.values().any(places)
        };
        let services = || self.services.values();
        if services().any(Service::scanning) {
            Some(BackgroundWork::Indexing)
        } else if self.wanted.is_some() || services().any(waiting) {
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
    pub(super) fn stale(&mut self, files: Option<&[PathBuf]>) {
        for service in self.services.values_mut() {
            match files {
                Some(files) => (files.iter()).for_each(|file| service.server.stale(Some(file))),
                None => service.server.stale(None),
            }
        }
    }

    /// Модули языков сервера `command` ждут Ctrl+B: открытие файла его не запускает.
    fn defer_start(&mut self, command: &lsp::Program) {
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
    use crate::app::{Event, Msg};
    use crate::lsp::msg::ServersMsg;
    use serde_json::json;
    use std::time::Duration;

    /// Ctrl+B в начале текста вкладки 0.
    fn define() -> crate::lang::nav::msg::NavMsg {
        let (method, at, from) = (
            Places::Definition,
            None,
            Some(pepe_core::Cursor { line: 0, column: 0 }),
        );

        crate::lang::nav::msg::NavMsg::Define { method, at, from }
    }

    #[test]
    fn server_that_stops_at_once_waits_for_ctrl_b() {
        let (mut app, events) = crate::app::tests::with_tab("stops.php", "<?php\n");
        app.parts.files.open_project(std::env::temp_dir());
        let php = Language::Php.module();
        let command: lsp::Program = vec!["true".into()];
        app.parts.lsp.provided.insert(php, command.clone());
        app.prepare_server(Language::Php);
        let id = app.parts.lsp.services[&command].server.id;
        loop {
            let event = events
                .recv_timeout(Duration::from_secs(10))
                .expect("сервер");
            if let Event::Reply(msg @ Msg::Servers(ServersMsg::Stopped { id: stopped })) = event
                && stopped == id
            {
                app.send(msg);
                break;
            }
        }
        app.prepare_server(Language::Php);
        assert!(app.parts.lsp.services.is_empty());
        crate::app::tests::opened(&mut app, 0);
        app.send(define());
        crate::app::tests::command_ready(&mut app, &events);
        assert!(app.parts.lsp.services.contains_key(&command));
    }

    #[test]
    fn server_refusing_to_start_waits_for_ctrl_b() {
        let (mut app, events) = crate::app::tests::with_tab("refuses.php", "<?php\n");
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
        crate::app::tests::opened(&mut app, 0);
        app.send(define());
        crate::app::tests::command_ready(&mut app, &events);
        assert!(app.parts.lsp.services.contains_key(&command));
    }

    /// Сервер готов; `Servers` упал на ответе сервера: процессы закрыты, вопросы забыты, по
    /// повтору текстов сервер языка запускается снова; копии сходятся.
    #[test]
    fn reset_after_panic_servers() {
        use crate::app::harness::{Harness, Part, Scene, Step, fake::Replies, scenario};
        let scene = |s: Scene| {
            let capabilities = json!({"capabilities": {"definitionProvider": true}});
            let replies = (Replies::new().on("initialize", capabilities))
                .on("textDocument/definition", json!([]));
            (s.settings("server.rust = rust-analyzer\ninlay_hints = off\n"))
                .project(&[("a.rs", "fn a() {}\n")])
                .server("rust", replies)
                .open("a.rs")
        };
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Servers, Step::Msg("Reply"));
            h.send(Part::Keymap, crate::lang::nav::msg::NavMsg::FollowLink);
            h.replies();
            h.run_all();
        };
        scenario!(C9, scene: scene, steps: fall).copies_agree();
    }

    #[test]
    fn failed_preparation_waits_for_ctrl_b() {
        let (mut app, _events) = crate::app::tests::with_tab("failed.php", "<?php\n");
        app.parts.files.open_project(std::env::temp_dir());
        let php = Language::Php.module();
        // Своя команда: подготовка ничего не ставит.
        app.parts
            .config
            .tune(|settings| settings.servers[php].command = "true".into());
        let command = Err("нет сети".into());
        app.send(ServersMsg::Provided {
            module: php,
            command,
        });
        app.prepare_server(Language::Php);
        assert!(app.parts.lsp.providing.is_empty());
        crate::app::tests::opened(&mut app, 0);
        app.send(define());
        assert!(app.parts.lsp.providing.contains(&php));
    }
}
