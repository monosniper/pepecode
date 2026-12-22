//! Процессы серверов языка: запуск, обмен сообщениями по протоколу и остановка.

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

/// Текст, который открыт у сервера: номер версии по протоколу и ревизия у редактора.
struct ServerDocument {
    version: i32,
    revision: u64,
}

/// Вопрос, на который сервер ещё не ответил: метод и куда передать ответ.
type PendingRequest = (&'static str, PendingReply<Result<Value, String>>);

/// Связь с процессом сервера.
struct ServerConnection {
    /// Сообщения серверу. Поток ввода пишет их по порядку после приветствия.
    outgoing: Sender<Value>,
    documents: HashMap<PathBuf, ServerDocument>,
    pending_requests: HashMap<u64, PendingRequest>,
    last_request_id: u64,
    /// `None` - процесс ещё не запущен.
    process: Option<Child>,
}

type ServerConnections = Arc<Mutex<BTreeMap<SubscriptionId, ServerConnection>>>;

pub(super) struct ServerProcesses {
    connections: ServerConnections,
    wake: WakeFn,
}

fn lock(
    connections: &Mutex<BTreeMap<SubscriptionId, ServerConnection>>,
) -> MutexGuard<'_, BTreeMap<SubscriptionId, ServerConnection>> {
    connections.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ServerConnection {
    fn send(&self, message: Value) {
        // Ошибка значит, что процесс кончился; об этом сообщит поток, который его читает.
        let _ = self.outgoing.send(message);
    }

    /// Учитывает уведомление о тексте и возвращает номер версии, с которым его отправить; `None` -
    /// этот файл у сервера не открыт.
    fn record_document(&mut self, notice: &DocumentNotice) -> Option<i32> {
        let path = notice.path();
        match notice {
            DocumentNotice::Open { text, .. } => {
                let document = ServerDocument {
                    version: 1,
                    revision: text.revision(),
                };
                self.documents.insert(path.to_owned(), document);

                Some(1)
            }
            DocumentNotice::Change { text, .. } => {
                let document = self.documents.get_mut(path)?;
                document.version += 1;
                document.revision = text.revision();

                Some(document.version)
            }
            DocumentNotice::Close(_) => {
                self.documents.remove(path).map(|document| document.version)
            }
        }
    }

    /// Ревизия текста, который открыт у сервера под этим путём. `Break` - `version` уже не
    /// нынешняя, и замечания к ней не нужны.
    fn document_revision(&self, path: &Path, version: Option<i32>) -> ControlFlow<(), Option<u64>> {
        match self.documents.get(path) {
            Some(document) if version.is_some_and(|version| version != document.version) => {
                ControlFlow::Break(())
            }
            document => ControlFlow::Continue(document.map(|document| document.revision)),
        }
    }
}

impl ServerProcesses {
    pub(super) fn new(wake: WakeFn) -> Self {
        ServerProcesses {
            connections: ServerConnections::default(),
            wake,
        }
    }

    /// Запускает сервер в отдельном потоке и читает его вывод до конца. Если сервер не запустился,
    /// приходит `NotStarted`, а когда кончился - `Exited`.
    pub(super) fn start_server(&self, start: ServerStart, sender: SubscriptionSender<ServerEvent>) {
        let (outgoing, queued_messages) = mpsc::channel();
        let connection = ServerConnection {
            outgoing,
            documents: HashMap::new(),
            pending_requests: HashMap::new(),
            last_request_id: 0,
            process: None,
        };
        lock(&self.connections).insert(sender.id(), connection);
        let (connections, wake) = (self.connections.clone(), self.wake.clone());
        panics::spawn("сервер языка", move || {
            let run = || run_server(&start, (&connections, queued_messages), (&sender, &wake));
            sender.send(match panics::catch(run) {
                Some(Err(error)) => ServerEvent::NotStarted(error),
                Some(Ok(())) | None => ServerEvent::Exited,
            });
            wake();
        });
    }

    /// Вызывает `action` для связи с сервером; `None` - сервер уже остановлен.
    fn with_connection<T>(
        &self,
        server: SubscriptionId,
        action: impl FnOnce(&mut ServerConnection) -> T,
    ) -> Option<T> {
        lock(&self.connections).get_mut(&server).map(action)
    }

    pub(super) fn notify_server(&self, server: SubscriptionId, notice: DocumentNotice) {
        if let Some(Some(version)) =
            self.with_connection(server, |connection| connection.record_document(&notice))
        {
            // Сообщение с большим текстом собирается без блокировки.
            let message = notice.into_message(version);
            self.with_connection(server, |connection| connection.send(message));
        }
    }

    pub(super) fn ask(
        &self,
        server: SubscriptionId,
        (method, params): (&'static str, Value),
        reply: PendingReply<Result<Value, String>>,
    ) {
        self.with_connection(server, |connection| {
            connection.last_request_id += 1;
            let id = connection.last_request_id;
            let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            connection.pending_requests.insert(id, (method, reply));
            connection.send(message);
        });
    }

    pub(super) fn cancel_request(&self, server: SubscriptionId, request: RequestId) {
        self.with_connection(server, |connection| {
            let pending_request = connection
                .pending_requests
                .iter()
                .find(|(_, (_, it))| it.id() == request);
            if let Some(id) = pending_request.map(|(id, _)| *id) {
                connection.pending_requests.remove(&id);
                // Протокол допускает только номера `i32`; без отмены можно обойтись.
                if let Ok(id) = i32::try_from(id) {
                    let id = NumberOrString::Number(id);
                    connection.send(notification::<Cancel>(&CancelParams { id }));
                }
            }
        });
    }

    pub(super) fn stop(&self, id: SubscriptionId) {
        let connection = lock(&self.connections).remove(&id);
        connection
            .and_then(|connection| connection.process)
            .into_iter()
            .for_each(process::end);
    }

    /// Останавливает все серверы: редактор закрывается.
    pub(super) fn close(&self) {
        let connections = std::mem::take(&mut *lock(&self.connections));
        let processes = connections
            .into_values()
            .filter_map(|connection| connection.process);
        processes.for_each(process::end);
    }
}

/// Запускает сервер, отправляет приветствие и читает его вывод до конца. Ошибка - сервер не
/// запустился.
fn run_server(
    start: &ServerStart,
    (connections, queued_messages): (&ServerConnections, Receiver<Value>),
    (sender, wake): (&SubscriptionSender<ServerEvent>, &WakeFn),
) -> Result<(), String> {
    log!("запуск языкового сервера: {}", lsp::shown(&start.command));
    // У сервера пониженный приоритет, чтобы индексация не замедляла окно.
    let command = platform::low_priority(&start.command);
    let mut process = Command::new(&command[0]);
    let process = platform::own_group(&mut process)
        .args(&command[1..])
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
    let mut unclaimed_process = Some(process);
    if let Some(connection) = lock(connections).get_mut(&sender.id()) {
        connection.process = unclaimed_process.take();
    }
    // Сервер остановили, пока он запускался.
    if let Some(process) = unclaimed_process {
        process::end(process);
        return Ok(());
    }
    let (mut input, output) = pipes.ok_or(t(UiText::ServerNoPipes))?;
    let mut output = BufReader::new(output);
    let send_event = |event: ServerEvent| {
        sender.send(event);
        wake();
    };

    let params = initialize::params(&start.root, start.options.clone());
    let initialize_request =
        json!({"jsonrpc": "2.0", "id": 0, "method": Initialize::METHOD, "params": params});
    panics::spawn("ввод сервера", move || {
        for outgoing_message in iter::once(initialize_request).chain(queued_messages) {
            if lsp::write(&mut input, &outgoing_message).is_err() {
                return;
            }
        }
    });
    while let Some(mut message) = lsp::read(&mut output) {
        let mut connections = lock(connections);
        let Some(connection) = connections.get_mut(&sender.id()) else {
            return Ok(());
        };
        match (message.get("id"), message.get("method")) {
            (Some(id), Some(_)) => {
                let result = lsp::empty_reply(&message);
                connection.send(json!({"jsonrpc": "2.0", "id": id, "result": result}));
            }
            (Some(id), None) if *id == json!(0) => {
                connection.send(notification::<Initialized>(&InitializedParams {}));
                send_event(ServerEvent::from_initialize(&mut message));
            }
            (Some(id), None) => {
                let pending_request = id
                    .as_u64()
                    .and_then(|id| connection.pending_requests.remove(&id));
                if let Some((method, reply)) = pending_request {
                    let refusal = refusal(&message);
                    if let Some(refusal) = &refusal {
                        log!("{method}: {refusal}");
                    }
                    let result = message.get_mut("result").map(Value::take);
                    reply.send(refusal.map_or(Ok(result.unwrap_or_default()), Err));
                    wake();
                }
            }
            (None, _) => {
                let event = ServerEvent::from_notification(&mut message, |path, version| {
                    connection.document_revision(path, version)
                });
                event.into_iter().for_each(send_event);
            }
        }
    }

    Ok(())
}
