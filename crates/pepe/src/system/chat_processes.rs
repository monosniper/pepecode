//! Процессы чатов Claude: запуск, сообщения, стенограмма на диске, конец.

use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{self, BufReader, Write},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use pepe_lib::{
    chat::{
        self, Chat as Process, ChatThreadInput as Pipes, ChatUpdate, LINE, prepare, read,
        read_stderr,
    },
    infra::{panics, process, util},
};
use pepe_ui::text::Phrase;
use serde_json::Value;

use super::{ChatEvent, ChatStart, WakeFn};
use crate::exec::work::{SubscriptionId, SubscriptionSender};

pub(super) struct ChatProcesses {
    chats: Mutex<BTreeMap<SubscriptionId, Process>>,
    wake: WakeFn,
}

impl ChatProcesses {
    pub(super) fn new(wake: WakeFn) -> Self {
        ChatProcesses {
            chats: Mutex::default(),
            wake,
        }
    }

    fn chats(&self) -> MutexGuard<'_, BTreeMap<SubscriptionId, Process>> {
        self.chats.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Поток чата: запуск, события до конца вывода, последним - `Ended`.
    pub(super) fn start_chat(&self, start: ChatStart, feed: SubscriptionSender<ChatEvent>) {
        let (chat, pipes) = Process::new();
        self.chats().insert(feed.id(), chat);
        let wake = self.wake.clone();
        panics::spawn("чат", move || {
            let tell = |signal| {
                feed.send(signal);
                wake();
            };
            if panics::catch(|| run(&start, pipes, &tell)).is_none() {
                log!("поток чата упал: {}", start.transcript.display());
            }
            tell(ChatEvent::Update(ChatUpdate::Ended));
        });
    }

    pub(super) fn say(&self, chat: SubscriptionId, text: &str) {
        if let Some(chat) = self.chats().get(&chat) {
            chat.send_user_message(text);
        }
    }

    pub(super) fn permit(&self, chat: SubscriptionId, id: &str, input: Option<Value>) {
        if let Some(chat) = self.chats().get(&chat) {
            chat.answer(id, input);
        }
    }

    /// Процесс гаснет вместе с чатом.
    pub(super) fn stop(&self, chat: SubscriptionId) {
        let chat = self.chats().remove(&chat);
        drop(chat);
    }

    /// Гасит всё: чаты редактора не переживают.
    pub(super) fn close(&self) {
        let chats = std::mem::take(&mut *self.chats());
        drop(chats);
    }
}

/// Запускает claude и читает его события до конца вывода. Чат, закрытый до запуска процесса,
/// процесс сразу гасит.
fn run(start: &ChatStart, pipes: Pipes, tell: &dyn Fn(ChatEvent)) {
    let ChatStart {
        command,
        root,
        session,
        transcript: script,
    } = start;
    let launch = prepare(command, root, session);
    let started = (launch.as_ref())
        .map_err(Clone::clone)
        .and_then(|launch| chat::spawn(launch, root, session));
    let (child, input, output, errors) = match started {
        Ok(started) => started,
        Err(error) => return tell(ChatEvent::Launched(Err(error))),
    };
    {
        let mut process = pipes.process.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*process, chat::Process::Closed) {
            return process::end(child);
        }
        *process = chat::Process::Running(child);
    }
    tell(ChatEvent::Launched(Ok(())));
    chat::write(input, pipes.lines);
    let said = panics::spawn("ошибки чата", move || read_stderr(errors));
    // Стенограмма на диске - копия для следующих запусков: вкладка получит текст и так. Файл
    // открывается при первой удачной попытке и держится до конца потока.
    let mut file: Option<fs::File> = None;
    let mut told = |update: ChatUpdate| {
        if let ChatUpdate::Appended(text) = &update {
            append(&mut file, script, text);
        }
        tell(ChatEvent::Update(update));
    };
    let mut open = false;
    for (line, cut) in util::lines(BufReader::new(output), LINE) {
        if cut {
            let skipped = Phrase::LineSkipped(LINE >> 20);
            told(ChatUpdate::Appended(format!("[pepe] {skipped}\n")));
            continue;
        }
        let Ok(event) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let (text, update) = read(&mut open, &event);
        if !text.is_empty() {
            told(ChatUpdate::Appended(text));
        }
        update.into_iter().for_each(&mut told);
    }
    // То, чем claude объясняет отказ запуска: без этого чат кончался бы молча.
    let said = said.join().unwrap_or_default();
    if !said.trim().is_empty() {
        told(ChatUpdate::Appended(format!("[claude] {}\n", said.trim())));
    }
}

fn append(file: &mut Option<fs::File>, script: &Path, text: &str) {
    if file.is_none() {
        *file = OpenOptions::new().append(true).open(script).ok();
    }
    if let Some(file) = file {
        let _ = file.write_all(text.as_bytes());
    }
}

/// Стенограмма нового чата в каталоге `home`: имя - номер новой сессии, первая строка - `title`.
pub(super) fn create_transcript(home: &Path, title: &str) -> Result<PathBuf, String> {
    let script = home.join(format!("{}.md", chat::session()?));
    let created = fs::create_dir_all(home).and_then(|()| {
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&script)
        {
            Ok(mut file) => file.write_all(title.as_bytes()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(error),
        }
    });

    created
        .map(|()| script.clone())
        .map_err(|error| format!("{}: {error}", script.display()))
}

/// Сохранённые чаты каталога `home`: стенограмма и первая реплика, свежие сверху.
pub(crate) fn saved_chats(home: &Path) -> Vec<(PathBuf, String)> {
    let files = fs::read_dir(home).into_iter().flatten().flatten();
    let mut chats: Vec<_> = files
        .filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file.path())))
        .collect();
    chats.sort_by(|one, other| other.cmp(one));

    (chats.into_iter())
        .filter_map(|(_, path)| Some((path.clone(), chat::first_line(&path)?)))
        .collect()
}
