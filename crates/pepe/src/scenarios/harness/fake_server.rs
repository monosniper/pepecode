//! Поддельные серверы языков и чаты: что им послали и что они отвечают.

use std::{
    collections::BTreeMap,
    fs,
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use lsp_types::{
    Diagnostic, DocumentSymbolResponse, Position,
    request::{DocumentSymbolRequest, HoverRequest, InlayHintRequest, Request as _},
};
use pepe_core::Snapshot;
use pepe_lib::{
    diag::Problem,
    lsp::{self},
};
use serde_json::{Value, json};

use super::*;
use crate::{
    config::{msg::ConfigMsg, view::Language},
    exec::work::{RequestId, SubscriptionId, SubscriptionSender},
    system::{
        ChatEvent, ChatStart, ChatUpdate, ServerEvent, ServerNotification, ServerStart, System,
    },
    texts::view::Text,
};

/// Так начинаются имена серверов, которые отвечают по записи.
pub(super) const RECORDED_SERVER_PREFIX: &str = "подложной сервер ";

/// Машина, на которой сделана запись: пока она задана, система отвечает только по ней.
#[derive(Default)]
pub struct RecordedMachine {
    /// Программы, которые есть на машине.
    pub programs: Vec<String>,
    /// Ответы серверов по модулям языков.
    pub servers: BTreeMap<usize, BTreeMap<String, Value>>,
}

pub(super) struct Server {
    pub(super) start: ServerStart,
    pub(super) started_at: Instant,
    pub(super) documents: BTreeMap<PathBuf, Snapshot>,
    pub(super) feed: SubscriptionSender<ServerEvent>,
}

impl Server {
    pub(super) fn language(&self) -> Language {
        first_language(&self.start)
    }
}

/// Первый язык сервера, которого запустили командой поддельной системы.
pub(super) fn first_language(start: &ServerStart) -> Language {
    let name = lsp::server_name(&start.command).unwrap();
    let module = match name.strip_prefix(RECORDED_SERVER_PREFIX) {
        Some(module) => module.parse().ok(),
        None => Language::TABLE.iter().position(|(_, it)| *it == name),
    };

    Language::TABLE[module.expect("команду дал поддельная система")].0
}

/// Считает ответ сервера по параметрам вопроса.
pub(super) type ComputeReply = Box<dyn Fn(&Value) -> Value + Send>;

/// Готовый ответ сервера, который ещё не послан.
pub(super) struct DelayedReply {
    pub(super) id: RequestId,
    pub(super) send: Box<dyn FnOnce() + Send>,
}

/// Процесс чата: с чем он запущен, что ему сказали и как ответили на его запросы разрешений.
pub(super) struct Chat {
    pub(super) start: ChatStart,
    pub(super) feed: SubscriptionSender<ChatEvent>,
    pub(super) messages: Vec<String>,
    pub(super) permission_answers: Vec<(String, bool)>,
}

/// Замечание `message` в том виде, в котором его прислал бы сервер.
pub fn sent_diagnostic(message: &str) -> Option<Arc<Diagnostic>> {
    Some(Arc::new(Diagnostic {
        message: message.into(),
        ..Default::default()
    }))
}

/// Что поддельный сервер отвечает на приветствие по умолчанию.
pub fn default_capabilities() -> Value {
    json!({"result": {"capabilities": {
        "textDocumentSync": 2,
        "documentSymbolProvider": true,
        "inlayHintProvider": true,
        "definitionProvider": true,
        "referencesProvider": true,
        "implementationProvider": true,
        "hoverProvider": true,
        "completionProvider": {},
    }}})
}

/// Сколько байт в `text` до места `position` протокола.
pub(super) fn offset(text: &str, position: Position) -> usize {
    let lines_before = text.split_inclusive('\n').take(position.line as usize);
    let line_start: usize = lines_before.map(str::len).sum();
    let line = text[line_start..].split('\n').next().unwrap();
    let chars = line
        .chars()
        .take(lsp::column(line, position.character as usize));

    line_start + chars.map(char::len_utf8).sum::<usize>()
}

impl FakeState {
    /// Записанный ответ сервера на вопрос `method`.
    pub(super) fn recorded_reply(&self, server: SubscriptionId, method: &str) -> Option<Value> {
        let module = self.servers.get(&server)?.language().module();

        self.recording.as_ref()?.servers[&module]
            .get(method)
            .cloned()
    }

    /// Ответ, который сценарий не задал. На вопрос о слове - само слово и сколько байт в проекте
    /// видит сервер, на вопросы о структуре файла и о подсказках в коде - сколько байт в тексте.
    pub(super) fn default_reply(
        &self,
        server: SubscriptionId,
        (method, params): (&str, &Value),
        visible_bytes: u64,
    ) -> Value {
        let reply_mark = self.reply_mark;
        let document_path = params["textDocument"]["uri"].as_str().and_then(lsp::path);
        let document =
            document_path.and_then(|path| self.servers.get(&server)?.documents.get(&path));
        let Some(document) = document else {
            return Value::Null;
        };
        let zero = json!({"line": 0, "character": 0});
        let size_label = format!("{} байт{reply_mark}", document.len_bytes());
        match method {
            HoverRequest::METHOD => {
                let position: Position =
                    serde_json::from_value(params["position"].clone()).unwrap();
                let line = document.line(position.line as usize);
                let column = lsp::column(&line, position.character as usize);
                let Some((start, end)) = document.word_at(position.line as usize, column) else {
                    return Value::Null;
                };
                let word: String = line.chars().skip(start).take(end - start).collect();

                json!({"contents": format!("{word}{reply_mark} {visible_bytes}")})
            }
            DocumentSymbolRequest::METHOD => {
                let range = json!({"start": zero, "end": zero});

                json!([{"name": size_label, "kind": 5, "range": range, "selectionRange": range}])
            }
            InlayHintRequest::METHOD => json!([{"position": zero, "label": size_label}]),
            _ => Value::Null,
        }
    }
}

/// Имя первого символа в структуре файла.
pub fn first_symbol_name(response: &DocumentSymbolResponse) -> &str {
    match response {
        DocumentSymbolResponse::Nested(symbols) => &symbols[0].name,
        DocumentSymbolResponse::Flat(symbols) => &symbols[0].name,
    }
}

impl Harness {
    /// Уведомления серверам с прошлого вызова.
    pub fn take_notices(&self) -> Vec<String> {
        std::mem::take(&mut self.system.state().notices)
    }

    /// Сколько вопросов отменено, пока сервер держал ответ.
    pub fn cancelled_requests(&self) -> usize {
        self.system.state().cancelled_requests
    }

    /// Меняет приписку к ответам сервера, чтобы отличить новый ответ от прежнего.
    pub fn set_reply_mark(&self, reply_mark: &'static str) {
        self.system.state().reply_mark = reply_mark;
    }

    /// Текст файла, который сейчас знает сервер.
    pub fn server_text(&self, name: &str) -> Option<String> {
        let (state, path) = (self.system.state(), self.path(name));
        let mut servers = state.servers.values();

        servers.find_map(|server| Some(server.documents.get(&path)?.text()))
    }

    /// Сколько раз у серверов спросили о слове.
    pub fn hover_requests(&self) -> usize {
        self.system.state().hover_requests
    }

    pub fn servers(&self) -> Vec<Language> {
        self.system
            .state()
            .servers
            .values()
            .map(Server::language)
            .collect()
    }

    /// Сколько серверов запущено за всё время.
    pub fn server_start_count(&self) -> usize {
        self.system.state().started_server_count
    }

    /// Все серверы присылают по замечанию к строкам `lines` нынешнего текста.
    pub fn problems(&self, name: &str, lines: &[usize]) {
        let path = self.path(name);
        let revision = Some(self.see::<Text>(&path).unwrap().revision());
        let problems = lines.iter().map(|&line| {
            let start = pepe_core::TextPosition { line, column: 0 };

            let message = format!("замечание {line}");

            Problem {
                start,
                end: start,
                is_error: true,
                diagnostic: sent_diagnostic(&message),
                message,
            }
        });
        let problems = problems.collect();
        self.signal(|| ServerEvent::Problems {
            path: path.clone(),
            revision,
            problems: Vec::clone(&problems),
        });
    }

    /// Система отвечает по записи `recording`.
    pub fn answer_from_recording(&self, recording: RecordedMachine) {
        self.system.state().recording = Some(recording);
    }

    /// Команда сервера не находится по причине `error`; `None` - снова находится.
    pub fn no_server(&self, error: Option<&str>) {
        self.system.state().server_lookup_error = error.map(Into::into);
    }

    /// Серверы, чьи команды искали.
    pub fn server_lookups(&self) -> Vec<String> {
        let state = self.system.state();

        (state.server_lookups.iter())
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// Корни проектов, для которых искали команды серверов.
    pub fn server_lookup_roots(&self) -> Vec<PathBuf> {
        let state = self.system.state();

        (state.server_lookups.iter())
            .map(|(_, root)| root.clone())
            .collect()
    }

    pub fn starts(&self) -> Vec<ServerStart> {
        self.system.state().server_starts.clone()
    }

    /// По каждой правке, посланной серверам с прошлого вызова: послана ли она диапазоном.
    pub fn changes_by_range(&self) -> Vec<bool> {
        std::mem::take(&mut self.system.state().changes_by_range)
    }

    /// Сервер языка считается упавшим при запуске: `check` не ждёт его работы.
    pub fn fail_server_start(&self, language: Language) {
        self.system.state().failed_servers.insert(language);
    }

    /// Меняет команду сервера Python; языки остаются прежними.
    pub fn other_command(&mut self, command: &str) {
        self.system.state().failed_servers.remove(&Language::Python);
        self.exec
            .send(ConfigMsg::Settings(scenario_settings(command)));
    }

    /// С чем запускали чаты, по порядку.
    pub fn started_chats(&self) -> Vec<ChatStart> {
        self.system.state().started_chats.clone()
    }

    /// Стенограммы идущих чатов.
    pub fn chats(&self) -> Vec<PathBuf> {
        let state = self.system.state();

        state
            .chats
            .values()
            .map(|it| it.start.transcript.clone())
            .collect()
    }

    /// Что сказали чату стенограммы `transcript` и как ответили на его запросы разрешений.
    pub fn chat_messages(&self, transcript: &Path) -> (Vec<String>, Vec<(String, bool)>) {
        let state = self.system.state();
        let chat = state
            .chats
            .values()
            .find(|it| it.start.transcript == transcript);

        chat.map_or_else(Default::default, |it| {
            (it.messages.clone(), it.permission_answers.clone())
        })
    }

    /// Процесс чата стенограммы `transcript` посылает событие. Дописанный текст сначала попадает в
    /// файл, как у настоящей системы.
    pub fn claude(&mut self, transcript: &Path, event: ChatEvent) {
        if let ChatEvent::Update(ChatUpdate::Appended(text)) = &event {
            self.claude_wrote(transcript, text);
        }
        self.claude_said(transcript, event);
    }

    /// Процесс чата дописал `text` в файл стенограммы, но сообщить об этом ещё не успел.
    pub fn claude_wrote(&self, transcript: &Path, text: &str) {
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(transcript)
            .unwrap();
        std::io::Write::write_all(&mut file, text.as_bytes()).unwrap();
    }

    /// Процесс чата стенограммы `transcript` посылает событие, и оно доставляется.
    pub fn claude_said(&mut self, transcript: &Path, event: ChatEvent) {
        let feed = {
            let state = self.system.state();
            let chat = state
                .chats
                .values()
                .find(|it| it.start.transcript == transcript);
            chat.expect("чат идёт").feed.clone()
        };
        feed.send(event);
        self.settle();
    }

    /// Все серверы посылают событие, о котором их не спрашивали.
    pub fn signal(&self, event: impl Fn() -> ServerEvent) {
        for server in self.system.state().servers.values() {
            server.feed.send(event());
        }
    }

    /// Все серверы присылают уведомление `notification`.
    pub fn send_server_notification(&self, notification: &Value) {
        let state = self.system.state();
        for server in state.servers.values() {
            let open_revision = |path: &Path, _| {
                ControlFlow::Continue(server.documents.get(path).map(Snapshot::revision))
            };
            let event = ServerNotification::parse(&mut notification.clone())
                .and_then(|notification| notification.into_event(open_revision));
            server
                .feed
                .send(event.expect("уведомление нужно редактору"));
        }
    }

    /// Отныне серверы отвечают на приветствие сообщением `response`; `None` - молчат.
    pub fn set_initialize_result(&self, response: Option<Value>) {
        self.system.state().capabilities = response;
    }

    /// Все серверы отвечают на приветствие.
    pub fn servers_ready(&self) {
        self.signal(|| ServerEvent::from_initialize(&mut default_capabilities()));
    }

    /// На вопрос `method` сервер отвечает `reply`.
    pub fn answers(&self, method: &str, reply: Result<Value, &str>) {
        let state = &mut *self.system.state();
        state
            .computed_replies
            .retain(|(reply_method, _)| reply_method != method);
        let replies = &mut state.scripted_replies;
        replies.retain(|(reply_method, _)| reply_method != method);
        replies.push((method.into(), reply.map_err(Into::into)));
    }

    /// Ответ сервера на вопрос `method` считает `compute` по параметрам вопроса.
    pub fn answers_with(&self, method: &str, compute: impl Fn(&Value) -> Value + Send + 'static) {
        let computed = &mut self.system.state().computed_replies;
        computed.retain(|(reply_method, _)| reply_method != method);
        computed.push((method.into(), Box::new(compute)));
    }

    /// Параметры вопросов `method`, посланных серверам с прошлого вызова.
    pub fn take_requests(&self, method: &str) -> Vec<Value> {
        let requests = &mut self.system.state().server_requests;
        let matching = requests.extract_if(.., |(asked_method, _)| asked_method == method);

        matching.map(|(_, params)| params).collect()
    }

    /// Процессы всех серверов завершаются сами.
    pub fn servers_die(&self) {
        let now = self.system.now();
        let state = &mut *self.system.state();
        for server in state.servers.values() {
            if now - server.started_at < Duration::from_secs(60) {
                state.failed_servers.insert(server.language());
            }
            server.feed.send(ServerEvent::Exited);
        }
    }
}
