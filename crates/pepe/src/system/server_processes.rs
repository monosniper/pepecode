//! Процессы серверов языка: запуск, обмен сообщениями по протоколу и остановка.

use pepe_core::visible_path;
use std::{
    collections::{BTreeMap, HashMap},
    io::BufReader,
    iter,
    ops::ControlFlow,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use lsp_types::{
    CancelParams, InitializedParams, NumberOrString,
    notification::{Cancel, Exit, Initialized, Notification},
    request::{Initialize, Request, Shutdown},
};
use pepe_lib::{
    infra::{failure::Failure, panics, process, secrets::without_secrets},
    lsp::{self, initialize, server_progress::WorkTokens, traffic::TrafficLog},
    platform,
};
use pepe_ui::text::{Phrase, UiText, shown};
use serde_json::{Value, json};

use super::{
    DocumentNotice, ServerEvent, ServerNotification, ServerStart, WakeFn, notification, refusal,
};
use crate::exec::work::{PendingReply, RequestId, SubscriptionId, SubscriptionSender};

/// Текст, который открыт у сервера: номер версии по протоколу и ревизия у редактора.
struct ServerDocument {
    version: i32,
    revision: u64,
}

/// Вопрос, на который сервер ещё не ответил: метод и куда передать ответ.
type PendingRequest = (&'static str, PendingReply<Result<Value, Failure>>);

/// Связь с процессом сервера.
struct ServerConnection {
    /// Сообщения серверу. Поток ввода пишет их по порядку после приветствия.
    message_sender: Sender<Value>,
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
        let _ = self.message_sender.send(message);
    }

    /// Шлёт серверу `shutdown` и `exit` и отдаёт его процесс; `None` - он ещё не запущен.
    fn shut_down(mut self) -> Option<Child> {
        let id = self.last_request_id + 1;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": Shutdown::METHOD}));
        self.send(json!({"jsonrpc": "2.0", "method": Exit::METHOD}));

        self.process.take()
    }

    /// Учитывает уведомление о тексте и возвращает номер версии, с которым его отправить; `None` -
    /// этот файл у сервера не открыт. Уведомление не о тексте отправляется всегда.
    fn record_document(&mut self, notice: &DocumentNotice) -> Option<i32> {
        let Some(path) = notice.path() else {
            return Some(0);
        };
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
            DocumentNotice::Save { .. } => {
                self.documents.get(path).map(|document| document.version)
            }
            DocumentNotice::WatchedFiles(_) => Some(0),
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
        let (message_sender, queued_messages) = mpsc::channel();
        let connection = ServerConnection {
            message_sender,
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
                Some(Ok(())) => ServerEvent::Exited,
                // Сам сервер мог и работать: упал поток, который его читал.
                None => ServerEvent::NotStarted(UiText::InternalError.into()),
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
        reply: PendingReply<Result<Value, Failure>>,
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

    /// Просит сервер завершиться: он успевает сохранить индекс. Окно этого не ждёт.
    pub(super) fn stop(&self, id: SubscriptionId) {
        let connection = lock(&self.connections).remove(&id);
        if let Some(process) = connection.and_then(ServerConnection::shut_down) {
            panics::spawn("остановка сервера", move || {
                end_after_grace(vec![process])
            });
        }
    }

    /// Останавливает все серверы: редактор закрывается.
    pub(super) fn close(&self) {
        let connections = std::mem::take(&mut *lock(&self.connections));
        let processes = connections
            .into_values()
            .filter_map(ServerConnection::shut_down);
        end_after_grace(processes.collect());
    }
}

/// Сколько ждать сервера, которого попросили завершиться.
const SHUTDOWN_GRACE: Duration = Duration::from_millis(500);

/// Ждёт процессы не дольше `SHUTDOWN_GRACE` на всех, а оставшиеся завершает.
fn end_after_grace(mut processes: Vec<Child>) {
    let started_at = Instant::now();
    while started_at.elapsed() < SHUTDOWN_GRACE {
        processes.retain_mut(|process| !matches!(process.try_wait(), Ok(Some(_))));
        if processes.is_empty() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    processes.into_iter().for_each(process::end);
}

fn program_failure(start: &ServerStart, failure: Failure) -> Failure {
    let program = shown(lsp::command_text(&start.command));

    failure.of(Phrase::NotStarted(program))
}

/// Проверяет, что программу сервера можно запустить: `nice` запустился бы и без неё, и такая ошибка
/// выглядела бы завершением сервера. Относительный путь отсчитывается от каталога проекта.
fn check_program(start: &ServerStart) -> Result<(), Failure> {
    let program = start.root.join(&start.command[0]);
    match platform::is_executable(&program) {
        true => Ok(()),
        false => Err(program_failure(
            start,
            Phrase::NoProgram(shown(visible_path(&program))).into(),
        )),
    }
}

/// Запускает сервер, отправляет приветствие и читает его вывод до конца. Ошибка - сервер не
/// запустился.
fn run_server(
    start: &ServerStart,
    (connections, queued_messages): (&ServerConnections, Receiver<Value>),
    (sender, wake): (&SubscriptionSender<ServerEvent>, &WakeFn),
) -> Result<(), Failure> {
    log!(
        "запуск языкового сервера: {}",
        lsp::command_text(&start.command)
    );
    check_program(start)?;
    // У сервера пониженный приоритет, чтобы индексация не замедляла окно.
    let command = platform::low_priority(&start.command);
    let traffic = TrafficLog::start(&start.command);
    let mut process = process::command(&command[0]);
    let process = platform::own_group(&mut process)
        .args(&command[1..])
        .current_dir(&start.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut process = process
        .spawn()
        .map_err(|error| program_failure(start, error.into()))?;
    let pipes = process.stdin.take().zip(process.stdout.take());
    if let Some(stderr) = process.stderr.take() {
        let command = lsp::command_text(&start.command);
        // Здесь сервер объясняет, почему остановился.
        panics::spawn("ошибки сервера", move || {
            let first_bytes = Mutex::default();
            process::read_start(stderr, &first_bytes);
            let first_bytes = first_bytes
                .into_inner()
                .unwrap_or_else(PoisonError::into_inner);
            let text = String::from_utf8_lossy(&first_bytes);
            if !text.trim().is_empty() {
                let text = without_secrets(text.trim());
                log!("ошибки сервера {}: {text}", without_secrets(&command));
            }
        });
    }
    let mut unclaimed_process = Some(process);
    if let Some(connection) = lock(connections).get_mut(&sender.id()) {
        connection.process = unclaimed_process.take();
    }
    // Сервер остановили, пока он запускался.
    if let Some(process) = unclaimed_process {
        process::end(process);
        return Ok(());
    }
    let (mut input, output) = pipes.ok_or(UiText::ServerNoPipes)?;
    let mut output = BufReader::new(output);
    let server = sender.id();
    let send_event = |event: ServerEvent| {
        sender.send(event);
        wake();
    };
    let send_message = |message: Value| {
        if let Some(connection) = lock(connections).get(&server) {
            connection.send(message);
        }
    };

    let params = initialize::params(&start.root, start.options.clone());
    let initialize_request =
        json!({"jsonrpc": "2.0", "id": 0, "method": Initialize::METHOD, "params": params});
    let sent_traffic = traffic.clone();
    panics::spawn("ввод сервера", move || {
        for outgoing_message in iter::once(initialize_request).chain(queued_messages) {
            if let Some(traffic) = &sent_traffic {
                traffic.sent(&outgoing_message);
            }
            if lsp::write(&mut input, &outgoing_message).is_err() {
                return;
            }
        }
    });
    let mut work_tokens = WorkTokens::new(start.background_works);
    // Блокировка держится, только пока меняется связь: разбор большого сообщения и отправка событий
    // не задерживают остальные серверы.
    while let Some((mut message, size)) = lsp::read(&mut output) {
        if let Some(traffic) = &traffic {
            traffic.received(&message, size);
        }
        if !lock(connections).contains_key(&server) {
            // Сервер останавливают: ответы больше не нужны, но без читателя он оборвался бы на
            // полуслове.
            continue;
        }
        match (message.get("id"), message.get("method")) {
            (Some(_), Some(_)) => {
                send_message(work_tokens.reply(&message));
            }
            (Some(id), None) if *id == json!(0) => {
                send_message(notification::<Initialized>(&InitializedParams {}));
                send_event(ServerEvent::from_initialize(&mut message));
            }
            (Some(id), None) => {
                let pending_request = id.as_u64().and_then(|id| {
                    let mut connections = lock(connections);

                    connections.get_mut(&server)?.pending_requests.remove(&id)
                });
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
            (None, _) if work_tokens.accepts(&message) => {
                if traffic.is_some() {
                    let work = ServerEvent::work_description(&message);
                    work.into_iter().for_each(send_event);
                }
                let event = ServerNotification::parse(&mut message).and_then(|notification| {
                    notification.into_event(|path, version| match lock(connections).get(&server) {
                        Some(connection) => connection.document_revision(path, version),
                        None => ControlFlow::Break(()),
                    })
                });
                event.into_iter().for_each(send_event);
            }
            (None, _) => {}
        }
    }
    if let Some(traffic) = &traffic {
        traffic.ended();
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use pepe_lib::infra::util::TempDir;

    use super::*;

    #[test]
    fn server_without_the_right_to_run_is_refused_by_name() {
        let root = TempDir::new("server-program");
        let program = root.join("server");
        fs::write(&program, "").unwrap();
        for command in [program.clone().into_os_string(), "./server".into()] {
            let start = ServerStart {
                command: vec![command, "--stdio".into()],
                root: root.to_owned(),
                options: None,
                background_works: &[],
            };
            platform::set_mode(&program, 0o644).unwrap();
            let error = check_program(&start).unwrap_err();
            assert!(
                (error.to_string()).contains(&lsp::command_text(&start.command)),
                "{error}"
            );
            platform::set_mode(&program, 0o755).unwrap();
            assert_eq!(check_program(&start), Ok(()));
        }
    }

    /// Разбор замечаний идёт без связи с сервером, а версию текста сверяют с нею.
    #[test]
    fn problems_of_an_old_version_are_dropped() {
        let path = Path::new("/p/a.rs");
        let connection = ServerConnection {
            message_sender: mpsc::channel().0,
            documents: HashMap::from([(
                path.to_owned(),
                ServerDocument {
                    version: 2,
                    revision: 7,
                },
            )]),
            pending_requests: HashMap::new(),
            last_request_id: 0,
            process: None,
        };
        // Ревизия текста, к которому пришло замечание; `None` - замечание отброшено.
        let revision = |file: &str, version: Option<i32>| {
            let place = json!({"line": 0, "character": 0});
            let problem = json!({"range": {"start": place, "end": place}, "message": "плохо"});
            let uri = format!("file://{file}");
            let params = json!({"uri": uri, "version": version, "diagnostics": [problem]});
            let mut message =
                json!({"method": "textDocument/publishDiagnostics", "params": params});
            let notification = ServerNotification::parse(&mut message).unwrap();
            match notification
                .into_event(|path, version| connection.document_revision(path, version))?
            {
                ServerEvent::Problems {
                    revision, problems, ..
                } => {
                    assert_eq!(problems.len(), 1);
                    Some(revision)
                }
                _ => panic!("не замечания"),
            }
        };
        assert_eq!(revision("/p/a.rs", Some(1)), None);
        assert_eq!(revision("/p/a.rs", Some(3)), None);
        assert_eq!(revision("/p/a.rs", Some(2)), Some(Some(7)));
        assert_eq!(revision("/p/a.rs", None), Some(Some(7)));
        assert_eq!(revision("/p/b.rs", Some(1)), Some(None), "читан с диска");
    }

    /// Останавливаемый сервер сначала просят завершиться, а того, кто не слушает, завершают.
    #[test]
    fn stopped_server_is_asked_to_end_and_then_ended() {
        let (message_sender, sent) = mpsc::channel();
        let connection = ServerConnection {
            message_sender,
            documents: HashMap::new(),
            pending_requests: HashMap::new(),
            last_request_id: 7,
            process: Some(
                std::process::Command::new("sleep")
                    .arg("30")
                    .spawn()
                    .unwrap(),
            ),
        };
        let stubborn = connection.shut_down().unwrap();
        let methods: Vec<Value> = sent.iter().map(|it| it["method"].clone()).collect();
        assert_eq!(methods, ["shutdown", "exit"]);
        let obedient = std::process::Command::new("true").spawn().unwrap();
        let started_at = Instant::now();
        end_after_grace(vec![obedient]);
        assert!(started_at.elapsed() < SHUTDOWN_GRACE);
        end_after_grace(vec![stubborn]);
        assert!(started_at.elapsed() < Duration::from_secs(20));
    }
}
