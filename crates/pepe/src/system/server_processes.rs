//! Процессы серверов языка: запуск, разговор по протоколу, конец.

use std::{
    collections::{BTreeMap, HashMap},
    io::BufReader,
    iter,
    ops::ControlFlow,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{self, Receiver, Sender},
    },
};

use lsp_types::{
    CancelParams, InitializedParams, NumberOrString,
    notification::{Cancel, Initialized},
    request::{Initialize, Request},
};
use pepe_lib::{
    infra::{panics, process},
    lsp::{self, initialize},
    platform,
};
use pepe_ui::text::{Phrase, UiText, t};
use serde_json::{Value, json};

use super::{DocumentNotice, ServerEvent, ServerStart, WakeFn, notification, refusal};
use crate::exec::work::{PendingReply, RequestId, SubscriptionId, SubscriptionSender};

/// Текст у сервера: номер версии у него и ревизия.
struct ServerDocument {
    version: i32,
    revision: u64,
}

/// Вопрос без ответа: метод и место ответа.
type PendingRequest = (&'static str, PendingReply<Result<Value, String>>);

/// Разговор с процессом.
struct ServerConnection {
    /// Сообщения серверу: поток ввода пишет их по порядку после приветствия.
    outgoing: Sender<Value>,
    docs: HashMap<PathBuf, ServerDocument>,
    pending_requests: HashMap<u64, PendingRequest>,
    last_request_id: u64,
    /// `None` - процесс ещё не запущен.
    process: Option<Child>,
}

type ServerConnections = Arc<Mutex<BTreeMap<SubscriptionId, ServerConnection>>>;

pub(super) struct ServerProcesses {
    talks: ServerConnections,
    wake: WakeFn,
}

fn lock(
    talks: &Mutex<BTreeMap<SubscriptionId, ServerConnection>>,
) -> MutexGuard<'_, BTreeMap<SubscriptionId, ServerConnection>> {
    talks.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ServerConnection {
    fn send(&self, letter: Value) {
        // Процесс кончился: об этом скажет его поток.
        let _ = self.outgoing.send(letter);
    }

    /// Номер, под которым текст уведомления узнает сервер; `None` - он этого файла не держит.
    fn version(&mut self, note: &DocumentNotice) -> Option<i32> {
        let path = note.path();
        match note {
            DocumentNotice::Open { text, .. } => {
                let doc = ServerDocument {
                    version: 1,
                    revision: text.revision(),
                };
                self.docs.insert(path.to_owned(), doc);

                Some(1)
            }
            DocumentNotice::Change { text, .. } => {
                let doc = self.docs.get_mut(path)?;
                doc.version += 1;
                doc.revision = text.revision();

                Some(doc.version)
            }
            DocumentNotice::Close(_) => self.docs.remove(path).map(|doc| doc.version),
        }
    }

    /// Какой текст сервер держит под этим путём; замечания к другой его версии не нужны.
    fn document_revision(&self, path: &Path, version: Option<i32>) -> ControlFlow<(), Option<u64>> {
        match self.docs.get(path) {
            Some(doc) if version.is_some_and(|version| version != doc.version) => {
                ControlFlow::Break(())
            }
            doc => ControlFlow::Continue(doc.map(|doc| doc.revision)),
        }
    }
}

impl ServerProcesses {
    pub(super) fn new(wake: WakeFn) -> Self {
        ServerProcesses {
            talks: ServerConnections::default(),
            wake,
        }
    }

    /// Поток сервера: запуск, чтение до конца его вывода; не запустился - `NotStarted`, кончился -
    /// `Exited`.
    pub(super) fn start_server(&self, start: ServerStart, feed: SubscriptionSender<ServerEvent>) {
        let (letters, queue) = mpsc::channel();
        let talk = ServerConnection {
            outgoing: letters,
            docs: HashMap::new(),
            pending_requests: HashMap::new(),
            last_request_id: 0,
            process: None,
        };
        lock(&self.talks).insert(feed.id(), talk);
        let (talks, wake) = (self.talks.clone(), self.wake.clone());
        panics::spawn("сервер языка", move || {
            let listen = || run_server(&start, (&talks, queue), (&feed, &wake));
            feed.send(match panics::catch(listen) {
                Some(Err(error)) => ServerEvent::NotStarted(error),
                Some(Ok(())) | None => ServerEvent::Exited,
            });
            wake();
        });
    }

    /// Дело к серверу `server`; остановленному - ничего.
    fn with_connection<T>(
        &self,
        server: SubscriptionId,
        act: impl FnOnce(&mut ServerConnection) -> T,
    ) -> Option<T> {
        lock(&self.talks).get_mut(&server).map(act)
    }

    pub(super) fn notify_server(&self, server: SubscriptionId, note: DocumentNotice) {
        if let Some(Some(version)) = self.with_connection(server, |talk| talk.version(&note)) {
            // Большой текст собирается, никого не задерживая.
            let letter = note.into_message(version);
            self.with_connection(server, |talk| talk.send(letter));
        }
    }

    pub(super) fn ask(
        &self,
        server: SubscriptionId,
        (method, params): (&'static str, Value),
        answer: PendingReply<Result<Value, String>>,
    ) {
        self.with_connection(server, |talk| {
            talk.last_request_id += 1;
            let id = talk.last_request_id;
            let letter = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            talk.pending_requests.insert(id, (method, answer));
            talk.send(letter);
        });
    }

    pub(super) fn cancel_request(&self, server: SubscriptionId, request: RequestId) {
        self.with_connection(server, |talk| {
            let asked = talk
                .pending_requests
                .iter()
                .find(|(_, (_, it))| it.id() == request);
            if let Some(id) = asked.map(|(id, _)| *id) {
                talk.pending_requests.remove(&id);
                // Номер вне `i32` протокол назвать не даёт; отмена - лишь просьба.
                if let Ok(id) = i32::try_from(id) {
                    let id = NumberOrString::Number(id);
                    talk.send(notification::<Cancel>(&CancelParams { id }));
                }
            }
        });
    }

    pub(super) fn stop(&self, id: SubscriptionId) {
        let talk = lock(&self.talks).remove(&id);
        talk.and_then(|talk| talk.process)
            .into_iter()
            .for_each(process::end);
    }

    /// Останавливает всё: серверы редактора не переживают.
    pub(super) fn close(&self) {
        let talks = std::mem::take(&mut *lock(&self.talks));
        let processes = talks.into_values().filter_map(|talk| talk.process);
        processes.for_each(process::end);
    }
}

/// Запускает сервер, здоровается и читает его вывод до конца; отказ - не запустился.
fn run_server(
    start: &ServerStart,
    (talks, queue): (&ServerConnections, Receiver<Value>),
    (feed, wake): (&SubscriptionSender<ServerEvent>, &WakeFn),
) -> Result<(), String> {
    log!("запуск языкового сервера: {}", lsp::shown(&start.command));
    // Пониженный приоритет: индексация не отнимает процессор у окна.
    let niced = platform::low_priority(&start.command);
    let mut process = Command::new(&niced[0]);
    let process = platform::own_group(&mut process)
        .args(&niced[1..])
        .current_dir(&start.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut process = process.spawn().map_err(|error| {
        let program = &lsp::shown(&start.command);

        Phrase::NotStarted {
            program,
            error: &error,
        }
        .to_string()
    })?;
    let pipes = process.stdin.take().zip(process.stdout.take());
    let mut left = Some(process);
    if let Some(talk) = lock(talks).get_mut(&feed.id()) {
        talk.process = left.take();
    }
    // Остановлен, пока запускался.
    if let Some(process) = left {
        process::end(process);
        return Ok(());
    }
    let (mut input, output) = pipes.ok_or(t(UiText::ServerNoPipes))?;
    let mut output = BufReader::new(output);
    let tell = |signal: ServerEvent| {
        feed.send(signal);
        wake();
    };

    let params = initialize::params(&start.root, start.options.clone());
    let hello = json!({"jsonrpc": "2.0", "id": 0, "method": Initialize::METHOD, "params": params});
    panics::spawn("ввод сервера", move || {
        for letter in iter::once(hello).chain(queue) {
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
        match (message.get("id"), message.get("method")) {
            (Some(id), Some(_)) => {
                let result = lsp::empty_reply(&message);
                talk.send(json!({"jsonrpc": "2.0", "id": id, "result": result}));
            }
            (Some(id), None) if *id == json!(0) => {
                talk.send(notification::<Initialized>(&InitializedParams {}));
                tell(ServerEvent::from_initialize(&mut message));
            }
            (Some(id), None) => {
                let asked = id.as_u64().and_then(|id| talk.pending_requests.remove(&id));
                if let Some((method, answer)) = asked {
                    let refusal = refusal(&message);
                    if let Some(refusal) = &refusal {
                        log!("{method}: {refusal}");
                    }
                    let result = message.get_mut("result").map(Value::take);
                    answer.send(refusal.map_or(Ok(result.unwrap_or_default()), Err));
                    wake();
                }
            }
            (None, _) => {
                let signal = ServerEvent::from_notification(&mut message, |path, at| {
                    talk.document_revision(path, at)
                });
                signal.into_iter().for_each(tell);
            }
        }
    }

    Ok(())
}
