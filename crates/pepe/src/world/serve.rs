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
    infra::{guard, process},
    lsp::{self, initialize},
    platform,
};
use pepe_ui::text::{Phrase, Text, t};
use serde_json::{Value, json};

use super::{Note, ServerSignal, Start, Wake, notice, refusal};
use crate::exec::work::{PendingReply, RequestId, SubscriptionId, SubscriptionSender};

/// Текст у сервера: номер версии у него и ревизия.
struct Doc {
    version: i32,
    revision: u64,
}

/// Вопрос без ответа: метод и место ответа.
type Asked = (&'static str, PendingReply<Result<Value, String>>);

/// Разговор с процессом.
struct Talk {
    /// Сообщения серверу: поток ввода пишет их по порядку после приветствия.
    letters: Sender<Value>,
    docs: HashMap<PathBuf, Doc>,
    asked: HashMap<u64, Asked>,
    number: u64,
    /// `None` - процесс ещё не запущен.
    process: Option<Child>,
}

type Talks = Arc<Mutex<BTreeMap<SubscriptionId, Talk>>>;

pub(super) struct Serving {
    talks: Talks,
    wake: Wake,
}

fn lock(
    talks: &Mutex<BTreeMap<SubscriptionId, Talk>>,
) -> MutexGuard<'_, BTreeMap<SubscriptionId, Talk>> {
    talks.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Talk {
    fn send(&self, letter: Value) {
        // Процесс кончился: об этом скажет его поток.
        let _ = self.letters.send(letter);
    }

    /// Номер, под которым текст уведомления узнает сервер; `None` - он этого файла не держит.
    fn version(&mut self, note: &Note) -> Option<i32> {
        let path = note.path();
        match note {
            Note::Open { text, .. } => {
                let doc = Doc {
                    version: 1,
                    revision: text.revision(),
                };
                self.docs.insert(path.to_owned(), doc);

                Some(1)
            }
            Note::Change { text, .. } => {
                let doc = self.docs.get_mut(path)?;
                doc.version += 1;
                doc.revision = text.revision();

                Some(doc.version)
            }
            Note::Close(_) => self.docs.remove(path).map(|doc| doc.version),
        }
    }

    /// Какой текст сервер держит под этим путём; замечания к другой его версии не нужны.
    fn known(&self, path: &Path, version: Option<i32>) -> ControlFlow<(), Option<u64>> {
        match self.docs.get(path) {
            Some(doc) if version.is_some_and(|version| version != doc.version) => {
                ControlFlow::Break(())
            }
            doc => ControlFlow::Continue(doc.map(|doc| doc.revision)),
        }
    }
}

impl Serving {
    pub(super) fn new(wake: Wake) -> Self {
        Serving {
            talks: Talks::default(),
            wake,
        }
    }

    /// Поток сервера: запуск, чтение до конца его вывода; не запустился - `NotStarted`, кончился -
    /// `Lost`.
    pub(super) fn serve(&self, start: Start, feed: SubscriptionSender<ServerSignal>) {
        let (letters, queue) = mpsc::channel();
        let talk = Talk {
            letters,
            docs: HashMap::new(),
            asked: HashMap::new(),
            number: 0,
            process: None,
        };
        lock(&self.talks).insert(feed.id(), talk);
        let (talks, wake) = (self.talks.clone(), self.wake.clone());
        guard::spawn("сервер языка", move || {
            let listen = || listen(&start, (&talks, queue), (&feed, &wake));
            feed.send(match guard::catch(listen) {
                Some(Err(error)) => ServerSignal::NotStarted(error),
                Some(Ok(())) | None => ServerSignal::Lost,
            });
            wake();
        });
    }

    /// Дело к серверу `server`; погашенному - ничего.
    fn with<T>(&self, server: SubscriptionId, act: impl FnOnce(&mut Talk) -> T) -> Option<T> {
        lock(&self.talks).get_mut(&server).map(act)
    }

    pub(super) fn note(&self, server: SubscriptionId, note: Note) {
        if let Some(Some(version)) = self.with(server, |talk| talk.version(&note)) {
            // Большой текст собирается, никого не задерживая.
            let letter = note.letter(version);
            self.with(server, |talk| talk.send(letter));
        }
    }

    pub(super) fn ask(
        &self,
        server: SubscriptionId,
        (method, params): (&'static str, Value),
        answer: PendingReply<Result<Value, String>>,
    ) {
        self.with(server, |talk| {
            talk.number += 1;
            let id = talk.number;
            let letter = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            talk.asked.insert(id, (method, answer));
            talk.send(letter);
        });
    }

    pub(super) fn withdraw(&self, server: SubscriptionId, request: RequestId) {
        self.with(server, |talk| {
            let asked = talk.asked.iter().find(|(_, (_, it))| it.id() == request);
            if let Some(id) = asked.map(|(id, _)| *id) {
                talk.asked.remove(&id);
                // Номер вне `i32` протокол назвать не даёт; отмена - лишь просьба.
                if let Ok(id) = i32::try_from(id) {
                    let id = NumberOrString::Number(id);
                    talk.send(notice::<Cancel>(&CancelParams { id }));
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

    /// Гасит всё: серверы редактора не переживают.
    pub(super) fn close(&self) {
        let talks = std::mem::take(&mut *lock(&self.talks));
        let processes = talks.into_values().filter_map(|talk| talk.process);
        processes.for_each(process::end);
    }
}

/// Запускает сервер, здоровается и читает сказанное до конца вывода; отказ - не запустился.
fn listen(
    start: &Start,
    (talks, queue): (&Talks, Receiver<Value>),
    (feed, wake): (&SubscriptionSender<ServerSignal>, &Wake),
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
    // Погашен, пока запускался.
    if let Some(process) = left {
        process::end(process);
        return Ok(());
    }
    let (mut input, output) = pipes.ok_or(t(Text::ServerNoPipes))?;
    let mut output = BufReader::new(output);
    let tell = |signal: ServerSignal| {
        feed.send(signal);
        wake();
    };

    let params = initialize::params(&start.root, start.options.clone());
    let hello = json!({"jsonrpc": "2.0", "id": 0, "method": Initialize::METHOD, "params": params});
    guard::spawn("ввод сервера", move || {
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
                talk.send(notice::<Initialized>(&InitializedParams {}));
                tell(ServerSignal::greeted(&mut message));
            }
            (Some(id), None) => {
                let asked = id.as_u64().and_then(|id| talk.asked.remove(&id));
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
                let signal = ServerSignal::said(&mut message, |path, at| talk.known(path, at));
                signal.into_iter().for_each(tell);
            }
        }
    }

    Ok(())
}
