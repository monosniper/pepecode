//! Процессы серверов языка: запуск, разговор по протоколу, конец.

use std::{
    collections::{BTreeMap, HashMap},
    ffi::OsString,
    io::BufReader,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{self, Receiver, Sender},
    },
};

use lsp_types::{
    CancelParams, Diagnostic, DidChangeTextDocumentParams, DidCloseTextDocumentParams,
    DidOpenTextDocumentParams, DocumentSymbol, DocumentSymbolParams, DocumentSymbolResponse,
    HoverContents, HoverParams, InitializedParams, MarkedString, NumberOrString, Position,
    PublishDiagnosticsParams, TextDocumentContentChangeEvent, TextDocumentIdentifier,
    TextDocumentItem, TextDocumentPositionParams, VersionedTextDocumentIdentifier,
    notification::{
        Cancel, DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, Initialized,
        Notification, PublishDiagnostics,
    },
    request::{DocumentSymbolRequest, HoverRequest, Initialize, Request},
};
use pepe_core::Snapshot;
use pepe_lib::{
    infra::{guard, process},
    lsp::{self, initialize, registry},
    platform,
};
use pepe_ui::text::{Text, t};
use serde_json::{Value, json};

use super::{Language, Note, ServerReply, ServerSignal, Wake};
use crate::exec::work::{Feed, Later, RequestId, SubId};

/// Текст у сервера: номер версии у него и сам текст.
struct Doc {
    version: i32,
    text: Snapshot,
}

/// Вопрос, на который сервер ещё не ответил.
struct Asked {
    request: RequestId,
    answer: Later<ServerReply>,
    read: fn(Value) -> Option<String>,
}

/// Разговор с процессом.
struct Talk {
    language: Language,
    /// Сообщения серверу: поток ввода пишет их по порядку после приветствия.
    letters: Sender<Value>,
    docs: HashMap<PathBuf, Doc>,
    asked: HashMap<u64, Asked>,
    number: u64,
    /// `None` - процесс ещё не запущен.
    process: Option<Child>,
}

type Talks = Arc<Mutex<BTreeMap<SubId, Talk>>>;

/// Ищет команду сервера языка.
pub(super) type Locate = fn(Language) -> Result<Vec<OsString>, String>;

pub(super) struct Serving {
    talks: Talks,
    wake: Wake,
    locate: Locate,
}

fn lock(talks: &Mutex<BTreeMap<SubId, Talk>>) -> MutexGuard<'_, BTreeMap<SubId, Talk>> {
    talks.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Talk {
    fn notify<N: Notification>(&self, params: &N::Params) {
        self.send(json!({"jsonrpc": "2.0", "method": N::METHOD, "params": params}));
    }

    fn send(&self, letter: Value) {
        // Процесс кончился: об этом скажет его поток.
        let _ = self.letters.send(letter);
    }

    /// `whole` - весь текст открытого или правленого файла.
    fn note(&mut self, note: Note, whole: String) {
        match note {
            Note::Open(text) => {
                let version = 1;
                let item = TextDocumentItem::new(
                    lsp::uri(text.path()),
                    self.language.id().to_owned(),
                    version,
                    whole,
                );
                let params = DidOpenTextDocumentParams {
                    text_document: item,
                };
                self.notify::<DidOpenTextDocument>(&params);
                let path = text.path().to_owned();
                self.docs.insert(path, Doc { version, text });
            }
            Note::Change(text) => {
                let Some(doc) = self.docs.get_mut(text.path()) else {
                    return;
                };
                doc.version += 1;
                let uri = lsp::uri(text.path());
                let change = TextDocumentContentChangeEvent {
                    range: None,
                    range_length: None,
                    text: whole,
                };
                doc.text = text;
                let params = DidChangeTextDocumentParams {
                    text_document: VersionedTextDocumentIdentifier::new(uri, doc.version),
                    content_changes: vec![change],
                };
                self.notify::<DidChangeTextDocument>(&params);
            }
            Note::Close(path) => {
                self.docs.remove(&path);
                let params = DidCloseTextDocumentParams {
                    text_document: TextDocumentIdentifier::new(lsp::uri(&path)),
                };
                self.notify::<DidCloseTextDocument>(&params);
            }
        }
    }

    fn ask<R: Request>(
        &mut self,
        params: &R::Params,
        answer: Later<ServerReply>,
        read: fn(Value) -> Option<String>,
    ) {
        self.number += 1;
        let asked = Asked {
            request: answer.id(),
            answer,
            read,
        };
        self.asked.insert(self.number, asked);
        let (id, method) = (self.number, R::METHOD);
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
    }

    /// Замечания сервера; о тексте, который он уже не держит или держит другим, - ничего.
    fn problems(&self, params: Value) -> Option<ServerSignal> {
        let params: PublishDiagnosticsParams = serde_json::from_value(params).ok()?;
        let path = lsp::path(params.uri.as_str())?;
        let doc = self.docs.get(&path)?;
        if params.version.is_some_and(|version| version != doc.version) {
            return None;
        }
        let line = |it: Diagnostic| (it.range.start.line as usize, it.message);
        let (revision, lines) = (doc.text.revision(), params.diagnostics);

        Some(ServerSignal::Problems {
            path,
            revision,
            lines: lines.into_iter().map(line).collect(),
        })
    }
}

/// Текст подсказки: разметка, строка или строки подряд.
fn hover(result: Value) -> Option<String> {
    let part = |marked: MarkedString| match marked {
        MarkedString::String(text) => text,
        MarkedString::LanguageString(code) => code.value,
    };

    Some(match lsp::parse::<HoverRequest>(result)??.contents {
        HoverContents::Markup(markup) => markup.value,
        HoverContents::Scalar(marked) => part(marked),
        HoverContents::Array(parts) => parts.into_iter().map(part).collect::<Vec<_>>().join("\n\n"),
    })
}

/// Имена частей файла по порядку, по одному в строке.
fn outline(result: Value) -> Option<String> {
    fn names(symbols: Vec<DocumentSymbol>, found: &mut Vec<String>) {
        for symbol in symbols {
            found.push(symbol.name);
            names(symbol.children.unwrap_or_default(), found);
        }
    }
    let mut found = Vec::new();
    match lsp::parse::<DocumentSymbolRequest>(result)?? {
        DocumentSymbolResponse::Nested(tree) => names(tree, &mut found),
        DocumentSymbolResponse::Flat(list) => found.extend(list.into_iter().map(|it| it.name)),
    }

    Some(found.join("\n"))
}

/// Команда сервера языка, если он стоит: ставит его не край.
pub(super) fn locate(language: Language) -> Result<Vec<OsString>, String> {
    let custom = vec![registry::Custom::default(); Language::MODULES.len()];
    let entry = registry::entry(language.module(), &custom).ok_or(t(Text::EmptyServerCommand))?;
    let home = platform::home().unwrap_or_default();
    let servers = platform::data().unwrap_or_default().join("servers");
    let look = |name: &str| process::tool(name, &home);

    entry.located(&entry.dir(&servers), &home, &look, &|path| path.is_file())
}

impl Serving {
    pub(super) fn new(wake: Wake, locate: Locate) -> Self {
        Serving {
            talks: Talks::default(),
            wake,
            locate,
        }
    }

    /// Поток сервера: запуск, чтение до конца его вывода; как бы он ни кончился - `Lost`.
    pub(super) fn serve(&self, root: &Path, language: Language, feed: Feed<ServerSignal>) {
        let (letters, queue) = mpsc::channel();
        let talk = Talk {
            language,
            letters,
            docs: HashMap::new(),
            asked: HashMap::new(),
            number: 0,
            process: None,
        };
        lock(&self.talks).insert(feed.id(), talk);
        let (talks, wake, root) = (self.talks.clone(), self.wake.clone(), root.to_owned());
        let locate = self.locate;
        guard::spawn("сервер языка", move || {
            let listen = || {
                let command = locate(language)?;

                listen(&command, &root, (&talks, queue), (&feed, &wake))
            };
            if let Some(Err(error)) = guard::catch(listen) {
                log!("сервер языка {}: {error}", language.id());
            }
            feed.send(ServerSignal::Lost);
            wake();
        });
    }

    /// Дело к серверу `server`; погашенному - ничего.
    fn with(&self, server: SubId, act: impl FnOnce(&mut Talk)) {
        lock(&self.talks).get_mut(&server).map(act);
    }

    pub(super) fn note(&self, server: SubId, note: Note) {
        // Большой текст собирается, никого не задерживая.
        let whole = match &note {
            Note::Open(text) | Note::Change(text) => text.text(),
            Note::Close(_) => String::new(),
        };
        self.with(server, |talk| talk.note(note, whole));
    }

    pub(super) fn hover(
        &self,
        server: SubId,
        path: &Path,
        (line, column): (usize, usize),
        answer: Later<ServerReply>,
    ) {
        self.with(server, |talk| {
            let text = talk.docs.get(path).map(|doc| doc.text.line(line));
            let before = text.iter().flat_map(|text| text.chars().take(column));
            let units: usize = before.map(char::len_utf16).sum();
            let params = HoverParams {
                text_document_position_params: TextDocumentPositionParams {
                    text_document: TextDocumentIdentifier::new(lsp::uri(path)),
                    position: Position::new(line as u32, units as u32),
                },
                work_done_progress_params: Default::default(),
            };
            talk.ask::<HoverRequest>(&params, answer, hover);
        });
    }

    pub(super) fn outline(&self, server: SubId, path: &Path, answer: Later<ServerReply>) {
        let params = DocumentSymbolParams {
            text_document: TextDocumentIdentifier::new(lsp::uri(path)),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };
        self.with(server, |talk| {
            talk.ask::<DocumentSymbolRequest>(&params, answer, outline);
        });
    }

    pub(super) fn withdraw(&self, server: SubId, request: RequestId) {
        self.with(server, |talk| {
            let asked = talk.asked.iter().find(|(_, it)| it.request == request);
            if let Some(id) = asked.map(|(id, _)| *id) {
                talk.asked.remove(&id);
                talk.notify::<Cancel>(&CancelParams {
                    id: NumberOrString::Number(id as i32),
                });
            }
        });
    }

    pub(super) fn stop(&self, id: SubId) {
        let talk = lock(&self.talks).remove(&id);
        talk.and_then(|talk| talk.process)
            .into_iter()
            .for_each(process::end);
    }

    /// Гасит всё: серверы редактора не переживают.
    pub(super) fn close(&self) {
        let talks = std::mem::take(&mut *lock(&self.talks));
        let processes = talks.into_values().filter_map(|talk| talk.process);
        processes.for_each(process::end);
    }
}

/// Запускает `command` в каталоге `root`, здоровается и читает ответы до конца вывода.
fn listen(
    command: &[OsString],
    root: &Path,
    (talks, queue): (&Talks, Receiver<Value>),
    (feed, wake): (&Feed<ServerSignal>, &Wake),
) -> Result<(), String> {
    // Пониженный приоритет: индексация не отнимает процессор у окна.
    let niced = platform::low_priority(command);
    let mut process = Command::new(&niced[0]);
    let process = platform::own_group(&mut process)
        .args(&niced[1..])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut process = process.spawn().map_err(|error| error.to_string())?;
    let pipes = process.stdin.take().zip(process.stdout.take());
    let mut left = Some(process);
    if let Some(talk) = lock(talks).get_mut(&feed.id()) {
        talk.process = left.take();
    }
    // Погашен, пока запускался.
    if let Some(process) = left {
        process::end(process);
        return Ok(());
    }
    let (mut input, output) = pipes.ok_or(t(Text::ServerNoPipes))?;
    let mut output = BufReader::new(output);

    let params = initialize::params(root, None);
    let hello = json!({"jsonrpc": "2.0", "id": 0, "method": Initialize::METHOD, "params": params});
    lsp::write(&mut input, &hello).map_err(|error| error.to_string())?;
    // До ответа на приветствие сервер может прислать только уведомления.
    loop {
        let message = lsp::read(&mut output).ok_or(t(Text::ServerStopped))?;
        if message.get("id") == Some(&json!(0)) && message.get("method").is_none() {
            break;
        }
    }
    let params = InitializedParams {};
    let ready = json!({"jsonrpc": "2.0", "method": Initialized::METHOD, "params": params});
    lsp::write(&mut input, &ready).map_err(|error| error.to_string())?;
    if let Some(name) = lsp::server_name(command) {
        feed.send(ServerSignal::Ready(name));
        wake();
    }
    guard::spawn("ввод сервера", move || {
        for letter in queue {
            if lsp::write(&mut input, &letter).is_err() {
                return;
            }
        }
    });

    while let Some(mut message) = lsp::read(&mut output) {
        let mut talks = lock(talks);
        let Some(talk) = talks.get_mut(&feed.id()) else {
            return Ok(());
        };
        let method = message.get("method").and_then(Value::as_str);
        match (message.get("id"), method) {
            (Some(id), Some(_)) => {
                let result = lsp::empty_reply(&message);
                talk.send(json!({"jsonrpc": "2.0", "id": id, "result": result}));
            }
            (Some(id), None) => {
                let asked = id.as_u64().and_then(|id| talk.asked.remove(&id));
                let result = message.get_mut("result").map(Value::take);
                if let Some(asked) = asked {
                    let read = asked.read;
                    let text = result.and_then(read);
                    asked.answer.send(ServerReply(text));
                    wake();
                }
            }
            (None, Some(PublishDiagnostics::METHOD)) => {
                let params = message.get_mut("params").map(Value::take);
                if let Some(signal) = params.and_then(|params| talk.problems(params)) {
                    feed.send(signal);
                    wake();
                }
            }
            _ => {}
        }
    }

    Ok(())
}
