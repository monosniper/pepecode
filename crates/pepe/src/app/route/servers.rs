//! Маршрутизация к языковым серверам: текст вкладок, запуск и остановка, ответы.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Instant,
};

use lsp_types::{
    InitializedParams, PublishDiagnosticsParams, SemanticTokensResult,
    notification::{Initialized, Notification, PublishDiagnostics},
    request::{
        CodeActionRequest, CodeActionResolveRequest, Completion, DocumentSymbolRequest,
        GotoDefinition, HoverRequest, Initialize, InlayHintRequest, SemanticTokensFullRequest,
        SignatureHelpRequest,
    },
};
use serde_json::Value;

use crate::{
    app::{App, Event, LspEvent},
    chrome::status::BackgroundWork,
    lang::syntax::Language,
    lsp,
    lsp::{
        Server,
        language_servers::{
            Indexing, PendingRequest, ProgressUpdate, Service, TYPING,
            answers::{legend, offers_hierarchy, places},
            ask,
            questions::{ask_symbols, ask_tokens},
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
    /// Ответ языкового сервера с номером запуска `id` на запрос редактора.
    pub(crate) fn server_replied(&mut self, id: u64, mut message: Value) {
        let Some((command, service)) = self.lsp.by_id(id) else {
            return;
        };
        if message.get("method").and_then(Value::as_str) == Some(PublishDiagnostics::METHOD) {
            let params = message.get_mut("params").map(Value::take);
            return match serde_json::from_value::<PublishDiagnosticsParams>(
                params.unwrap_or_default(),
            ) {
                Ok(params) => self.diagnosed(id, params),
                Err(error) => log!("замечания не по протоколу: {error}"),
            };
        }
        if message.get("method").is_some() {
            let progress = lsp::progress(&message);
            let token = lsp::progress_token(&message);
            let scanning = service.scanning();
            let update = service
                .indexing
                .note(progress.as_ref().map(|(kind, _)| *kind));
            let kind = progress.as_ref().map(|(kind, _)| kind);
            service
                .indexing
                .note_share(kind, token, progress.and_then(|(_, done)| done));
            let done = service.indexing.share();
            match update {
                // Ход работы: меняется только доля в подписи, и кадр - только если она другая.
                ProgressUpdate::Report => {
                    let busy = service.indexing.busy();
                    if self.lsp.note_indexed(done, busy) {
                        self.redraw();
                    }
                    return;
                }
                ProgressUpdate::Other => return,
                ProgressUpdate::Changed => {}
            }
            // Доля сделанного, если сервер её сообщает, идёт в подпись индексации.
            let busy = service.indexing.busy();
            ask(service);
            // Знаки интерфейсов всех вкладок пересчитываются один раз - когда первый скан
            // закончился.
            let ready = scanning && !service.scanning();
            self.lsp.note_indexed(done, busy);
            self.rest();
            if ready {
                self.resolve_tabs();
            }

            return;
        }
        let number = message.get("id").and_then(Value::as_u64);
        // Ответ из кэша оставляет вопрос ждать свежего ответа сервера; свежий, совпавший
        // с показанным из кэша, не показывается снова.
        let show = service.server.should_show(&message);
        let asked = match message.get(lsp::cached::MARK).is_some() {
            true => number.and_then(|number| service.asked.get(&number).cloned()),
            false => number.and_then(|number| service.asked.remove(&number)),
        };
        let Some(asked) = asked else {
            return;
        };
        if !show {
            return self.rest();
        }
        let failure = message.get("error").map(|error| {
            let reason = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or(t(Text::NoExplanation));

            Phrase::ServerSays(&reason).to_string()
        });
        let result = message
            .get_mut("result")
            .map(Value::take)
            .unwrap_or_default();
        match (asked, failure) {
            (PendingRequest::Start, None) => {
                let hierarchy = offers_hierarchy(&result);
                let answer = lsp::parse::<Initialize>(result);
                let capabilities = answer.map(|answer| answer.capabilities).unwrap_or_default();
                service.ready = true;
                service.legend = legend(&capabilities);
                service.abilities = crate::lsp::language_servers::ServerCapabilities {
                    hierarchy,
                    ..crate::lsp::language_servers::ServerCapabilities::of(&capabilities)
                };
                (service.server).notify::<Initialized>(InitializedParams {}, None);
                ask(service);
                // Открытые файлы уходят серверу сразу: он присылает их ошибки.
                (0..self.tabs.len()).for_each(|index| self.sync_server(index));
            }
            (PendingRequest::Start, Some(failure)) => {
                // Сервер, который не начал работу, останавливается и ждёт Ctrl+B, как упавший
                // сразу после запуска.
                self.lsp.refused(&command);
                self.rest();
                let key = self.painter.key(pepe_ui::keys::Act::CodeDefinition);
                let failure = Phrase::ServerRestartsBy {
                    failure: &failure,
                    key: &key,
                };
                self.fail(failure.to_string());
            }
            (PendingRequest::Target(file, revision, word), failure) => {
                let places = lsp::locations(lsp::parse::<GotoDefinition>(result).flatten());
                self.answered_hover(
                    file,
                    revision,
                    word,
                    failure.is_none() && !places.is_empty(),
                );
            }
            (PendingRequest::Complete(file, revision), None) => {
                self.completed(file, revision, lsp::parse::<Completion>(result).flatten());
            }
            (PendingRequest::Complete(..), Some(failure)) => log!("дополнение: {failure}"),
            (PendingRequest::Info(file, revision, word), None) => {
                let hover = lsp::parse::<HoverRequest>(result).flatten();
                self.answered_info((file, revision, word), hover);
            }
            (PendingRequest::Info(..), Some(_)) => {}
            (PendingRequest::Tokens(file, revision), None) => {
                let data = match lsp::parse::<SemanticTokensFullRequest>(result).flatten() {
                    Some(SemanticTokensResult::Tokens(tokens)) => tokens.data,
                    Some(SemanticTokensResult::Partial(part)) => part.data,
                    None => Vec::new(),
                };
                let tokens = crate::lang::semantic_tokens::decode(&data, &service.legend);
                self.tokens_arrived(file, revision, tokens);
            }
            (PendingRequest::Tokens(..), Some(failure)) => {
                log!("семантическая подсветка: {failure}")
            }
            (PendingRequest::Symbols(file, revision), None) => {
                let symbols = lsp::parse::<DocumentSymbolRequest>(result).flatten();
                self.answered_symbols(file, revision, symbols);
            }
            (PendingRequest::Symbols(..), Some(failure)) => log!("структура файла: {failure}"),
            (PendingRequest::Fixes(file, revision, at), None) => {
                let actions = lsp::parse::<CodeActionRequest>(result).flatten();
                self.answered_fixes((file, revision, at), actions.unwrap_or_default());
            }
            (PendingRequest::Resolved(file, revision), None) => {
                let action = lsp::parse::<CodeActionResolveRequest>(result);
                self.resolved(file, revision, action);
            }
            (PendingRequest::Inlays(file, revision, lines), None) => {
                let hints = lsp::parse::<InlayHintRequest>(result).flatten();
                self.inlays_arrived((file, revision, lines), hints.unwrap_or_default());
            }
            (PendingRequest::Inlays(..), Some(failure)) => log!("подсказки в коде: {failure}"),
            (PendingRequest::Fixes(..) | PendingRequest::Resolved(..), Some(failure)) => {
                log!("быстрые исправления: {failure}");
            }
            (PendingRequest::Signature(file, revision, at), failure) => {
                let help = failure
                    .is_none()
                    .then(|| lsp::parse::<SignatureHelpRequest>(result));
                self.answered_signature((file, revision, at), help.flatten().flatten());
            }
            (PendingRequest::Hierarchy(step), _) => self.answered_hierarchy(step, result),
            (PendingRequest::Places(file, revision, method, at, from), failure) => {
                let answer = match failure {
                    Some(failure) => Err(failure),
                    None => Ok(lsp::locations(places(method, result))),
                };
                let question = number.unwrap_or_default();
                self.answered_places((file, revision, question), (method, at, from), answer);
            }
        }
    }
}
