//! Языковой сервер (LSP): дочерний процесс, с которым редактор обменивается сообщениями JSON
//! через его ввод и вывод (протокол - `pepe_lib::lsp`). Сервер запускается, когда его впервые о чём-то спрашивают.

pub mod cached;
pub(crate) mod language_servers;
pub(crate) mod msg;

use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    io::BufReader,
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::mpsc::{self, Sender},
};

use lsp_types::{
    notification::{Notification, PublishDiagnostics},
    request::Request,
};
use pepe_core::Snapshot;
use pepe_lib::lsp::{empty_reply, path, progress, read, shown, write};
use serde_json::{Value, json};

use crate::app::Reply;
use crate::infra::answers::{Answers, PendingQuestion};
use crate::lsp::{language_servers::Servers, msg::ServersMsg};
use crate::text::{self, Phrase, t};

/// Текст файла и указатель JSON на место в сообщении, куда его подставляет поток записи:
/// текст собирается в строку вне UI-потока.
pub type Text = Option<(Snapshot, &'static str)>;

/// Запущенный языковой сервер.
#[derive(Debug)]
pub struct Server {
    /// `None` только во время завершения.
    process: Option<Child>,
    /// Номер запуска: с ним приходят события этого сервера.
    pub id: u64,
    /// Сообщения серверу: их пишет в его ввод отдельный поток.
    input: Link,
    /// Ответы на прошлые вопросы, вопросы в ожидании свежего ответа и файлы, правленные
    /// с открытия: их закрытие возвращает серверу текст с диска.
    answers: Answers<Value>,
    asking: HashMap<u64, PendingQuestion>,
    edited: HashSet<PathBuf>,
    /// Ответы из кэша на заданные вопросы: их разбирают, как ответы сервера.
    known: Vec<Value>,
    /// Номер последнего запроса: номер называет вопрос серверу.
    requests: u64,
}

/// Чтение вывода сервера в потоке сервера: сообщения и конец работы - `Servers`.
type Listen = Box<dyn FnOnce(Reply<Servers>) + Send>;

/// Куда уходят сообщения серверу.
#[derive(Debug)]
enum Link {
    /// Очередь потока ввода процесса.
    Process(Sender<(Value, Text)>),
    /// Подложной сервер обвязки сценариев: ответы списком, без процесса.
    #[cfg(test)]
    Fake(crate::app::harness::fake::Replies),
}

impl Server {
    /// Запускает сервер с номером запуска `id` командой `command` в каталоге проекта `root`;
    /// второе - чтение его вывода в потоке сервера: сообщения и конец работы - `Servers`.
    pub fn start(command: &[OsString], root: &Path, id: u64) -> Result<(Self, Listen), String> {
        if command.is_empty() {
            return Err(t(text::Text::EmptyServerCommand).into());
        }
        #[cfg(test)]
        if let Some(replies) = crate::app::harness::fake::replies(command) {
            // Сказанное подложным сервером подаёт обвязка.
            let listen: Listen = Box::new(|reply| reply.end());
            return Ok((Self::new(None, id, Link::Fake(replies)), listen));
        }
        // Пониженный приоритет: полная индексация большого проекта идёт минутами на нескольких
        // ядрах и не должна отнимать процессор у окна и остальной системы.
        let niced = crate::platform::low_priority(command);
        let mut process = Command::new(&niced[0]);
        // Своя группа процессов: с сервером завершается и то, что он запустил.
        let mut process = crate::platform::own_group(&mut process)
            .args(&niced[1..])
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Журнал сервера не нужен ни терминалу редактора, ни его каналам.
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| {
                Phrase::NotStarted {
                    program: &shown(command),
                    error: &error,
                }
                .to_string()
            })?;
        let (pipe, output) = (process.stdin.take(), process.stdout.take());
        let (Some(mut pipe), Some(output)) = (pipe, output) else {
            crate::infra::process::end(process);
            return Err(t(text::Text::ServerNoPipes).into());
        };
        let (input, letters) = mpsc::channel::<(Value, Text)>();
        crate::infra::guard::spawn("ввод сервера", move || {
            for (mut message, text) in letters {
                if let Some((snapshot, place)) = text
                    && let Some(slot) = message.pointer_mut(place)
                {
                    *slot = snapshot.text().into();
                }
                if write(&mut pipe, &message).is_err() {
                    return;
                }
            }
        });
        let (output, replies) = (BufReader::new(output), input.clone());
        let server = Self::new(Some(process), id, Link::Process(input));

        Ok((
            server,
            Box::new(move |reply| listen(id, output, &replies, reply)),
        ))
    }

    fn new(process: Option<Child>, id: u64, input: Link) -> Self {
        Self {
            process,
            id,
            input,
            answers: Answers::new(cached::LIMIT),
            asking: HashMap::new(),
            edited: HashSet::new(),
            known: Vec::new(),
            requests: 0,
        }
    }

    /// Ответы из кэша, ещё не разобранные.
    fn take_known(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.known)
    }

    /// Отправляет запрос `R` и возвращает его номер: с ним придёт ответ. Известный ответ на тот
    /// же вопрос приходит раньше ответа сервера тем же событием, с полем `cached::MARK`.
    pub fn request<R: Request>(&mut self, params: R::Params) -> u64 {
        let method = R::METHOD;
        let params = serde_json::to_value(params).expect("типы протокола записываются в JSON");
        self.requests += 1;
        let id = self.requests;
        if let Some(key) = cached::key(method, &params) {
            let (known, asking) = self.answers.ask(key);
            if let Some(result) = known {
                (self.known).push(json!({"id": id, "result": result, cached::MARK: true}));
            }
            self.asking.insert(id, asking);
        }
        self.send(
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
            None,
        );

        id
    }

    /// Отправляет уведомление `N`: ответа на него нет.
    pub fn notify<N: Notification>(&mut self, params: N::Params, text: Text) {
        let method = N::METHOD;
        let params = serde_json::to_value(params).expect("типы протокола записываются в JSON");
        self.notification_sent(method, &params);
        self.send(
            json!({"jsonrpc": "2.0", "method": method, "params": params}),
            text,
        );
    }

    fn send(&self, message: Value, text: Text) {
        match &self.input {
            // Ошибка означает, что сервер завершился: конец работы придёт `Stopped`.
            Link::Process(input) => _ = input.send((message, text)),
            #[cfg(test)]
            Link::Fake(replies) => crate::app::harness::fake::heard(self.id, replies, &message),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Сервер не переживает редактор.
        self.process
            .take()
            .into_iter()
            .for_each(crate::infra::process::end);
    }
}

/// Читает сообщения сервера `id` из `output`, пока он работает, - `Servers`; конец - `Stopped`.
/// На запросы сервера к редактору (настройки, регистрация возможностей) - пустой ответ в его
/// ввод `replies`, иначе сервер может остановиться; из уведомлений нужны только ход работы и
/// замечания.
fn listen(
    id: u64,
    mut output: BufReader<ChildStdout>,
    replies: &Sender<(Value, Text)>,
    reply: Reply<Servers>,
) {
    while let Some(message) = read(&mut output) {
        let wanted = match (message.get("id"), message.get("method")) {
            (Some(request), Some(_)) => {
                let result = empty_reply(&message);
                let answer = json!({"jsonrpc": "2.0", "id": request, "result": result});
                if replies.send((answer, None)).is_err() {
                    break;
                }
                false
            }
            (Some(_), None) => true,
            (None, Some(method)) => {
                progress(&message).is_some() || method == PublishDiagnostics::METHOD
            }
            _ => false,
        };
        if wanted {
            reply.send(ServersMsg::Reply { id, message });
        }
    }
    reply.last(ServersMsg::Stopped { id });
}
