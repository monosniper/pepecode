//! Процессы чатов Claude: запуск, сообщения, стенограмма на диске и остановка.

use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{self, BufReader, Write},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use pepe_lib::{
    chat::{self, Chat, ChatThreadInput, ChatUpdate, MAX_OUTPUT_LINE, prepare, read, read_stderr},
    infra::{panics, process, util},
    platform::ensure_private_dir,
};
use pepe_ui::text::Phrase;
use serde_json::Value;

use super::{ChatEvent, ChatStart, WakeFn};
use crate::exec::work::{SubscriptionId, SubscriptionSender};

pub(super) struct ChatProcesses {
    chats: Mutex<BTreeMap<SubscriptionId, Chat>>,
    wake: WakeFn,
}

impl ChatProcesses {
    pub(super) fn new(wake: WakeFn) -> Self {
        ChatProcesses {
            chats: Mutex::default(),
            wake,
        }
    }

    fn chats(&self) -> MutexGuard<'_, BTreeMap<SubscriptionId, Chat>> {
        self.chats.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Запускает чат в отдельном потоке и читает его события, пока он не закроет вывод. Последним
    /// приходит `Ended`.
    pub(super) fn start_chat(&self, start: ChatStart, sender: SubscriptionSender<ChatEvent>) {
        let (chat, pipes) = Chat::new();
        self.chats().insert(sender.id(), chat);
        let wake = self.wake.clone();
        panics::spawn("чат", move || {
            let send_event = |event| {
                sender.send(event);
                wake();
            };
            if panics::catch(|| run(&start, pipes, &send_event)).is_none() {
                log!("поток чата упал: {}", start.transcript.display());
            }
            send_event(ChatEvent::Update(ChatUpdate::Ended));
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

    /// Закрывает чат; его процесс останавливает `drop`.
    pub(super) fn stop(&self, chat: SubscriptionId) {
        let chat = self.chats().remove(&chat);
        drop(chat);
    }

    /// Останавливает все чаты: редактор закрывается.
    pub(super) fn close(&self) {
        let chats = std::mem::take(&mut *self.chats());
        drop(chats);
    }
}

/// Запускает claude и читает его события, пока он не закроет вывод. Если чат закрыли раньше, чем
/// запустился процесс, сразу его останавливает.
fn run(start: &ChatStart, pipes: ChatThreadInput, send_event: &dyn Fn(ChatEvent)) {
    let ChatStart {
        command,
        root,
        session,
        transcript,
    } = start;
    let launch = prepare(command, root, session);
    let spawned = (launch.as_ref())
        .map_err(Clone::clone)
        .and_then(|launch| chat::spawn(launch, root, session));
    let (child, input, output, stderr) = match spawned {
        Ok(spawned) => spawned,
        Err(error) => return send_event(ChatEvent::Launched(Err(error))),
    };
    {
        let mut process = pipes.process.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*process, chat::Process::Closed) {
            return process::end(child);
        }
        *process = chat::Process::Running(child);
    }
    send_event(ChatEvent::Launched(Ok(())));
    chat::write(input, pipes.lines);
    let stderr_reader = panics::spawn("ошибки чата", move || read_stderr(stderr));
    // Стенограмма на диске нужна следующим запускам: вкладка получает текст и без неё. Файл
    // открывается при первой удачной попытке и остаётся открытым до конца потока.
    let mut file: Option<fs::File> = None;
    let mut send_update = |update: ChatUpdate| {
        if let ChatUpdate::Appended(text) = &update {
            append(&mut file, transcript, text);
        }
        send_event(ChatEvent::Update(update));
    };
    let mut is_message_open = false;
    for (line, is_truncated) in util::lines(BufReader::new(output), MAX_OUTPUT_LINE) {
        if is_truncated {
            let notice = Phrase::LineSkipped(MAX_OUTPUT_LINE >> 20).to_string();
            send_update(ChatUpdate::Appended(format!("[pepe] {notice}\n")));
            let (update, reply) = chat::skipped_event(&line, &notice);
            update.into_iter().for_each(&mut send_update);
            // Ошибка означает, что процесс завершился.
            let _ = reply.map(|reply| pipes.replies.send(reply));
            continue;
        }
        let Ok(event) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let (text, update) = read(&mut is_message_open, &event);
        if !text.is_empty() {
            send_update(ChatUpdate::Appended(text));
        }
        update.into_iter().for_each(&mut send_update);
    }
    // Здесь claude объясняет, почему не запустился: без этого чат закончился бы молча.
    let stderr_text = stderr_reader.join().unwrap_or_default();
    if !stderr_text.trim().is_empty() {
        send_update(ChatUpdate::Appended(format!(
            "[claude] {}\n",
            stderr_text.trim()
        )));
    }
}

fn append(file: &mut Option<fs::File>, transcript: &Path, text: &str) {
    if file.is_none() {
        *file = OpenOptions::new().append(true).open(transcript).ok();
    }
    if let Some(file) = file {
        let _ = file.write_all(text.as_bytes());
    }
}

/// Создаёт стенограмму нового чата в каталоге `home`: имя файла - номер новой сессии, первая
/// строка - `title`.
pub(super) fn create_transcript(home: &Path, title: &str) -> Result<PathBuf, String> {
    let transcript = home.join(format!("{}.md", chat::new_session_id()?));
    // Переписка доступна только владельцу.
    let result = ensure_private_dir(home).and_then(|()| match util::create_private(&transcript) {
        Ok(mut file) => file.write_all(title.as_bytes()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    });

    result
        .map(|()| transcript.clone())
        .map_err(|error| format!("{}: {error}", transcript.display()))
}

/// Сохранённые чаты каталога `home`: путь стенограммы и первая реплика, новые сверху.
pub(crate) fn saved_chats(home: &Path) -> Vec<(PathBuf, String)> {
    let files = fs::read_dir(home).into_iter().flatten().flatten();
    let mut chats: Vec<_> = files
        .filter_map(|file| {
            let metadata = file.metadata().ok().filter(fs::Metadata::is_file)?;

            Some((metadata.modified().ok()?, file.path()))
        })
        .collect();
    chats.sort_by(|one, other| other.cmp(one));

    (chats.into_iter())
        .filter_map(|(_, path)| Some((path.clone(), chat::first_line(&path)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use pepe_lib::{
        infra::util::TempDir,
        platform::{mode, set_mode},
    };

    use super::*;

    #[test]
    fn transcript_is_closed_to_other_users() {
        let state = TempDir::new("chat-private");
        let home = state.join("chats");
        fs::create_dir(&home).unwrap();
        set_mode(&home, 0o755).unwrap();
        let transcript = create_transcript(&home, "привет").unwrap();
        assert_eq!(mode(&home).unwrap() & 0o777, 0o700);
        assert_eq!(mode(&transcript).unwrap() & 0o777, 0o600);
        assert_eq!(fs::read_to_string(&transcript).unwrap(), "привет");
    }
}
