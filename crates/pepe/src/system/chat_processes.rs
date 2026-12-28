//! Процессы чатов Claude: запуск, сообщения, стенограмма на диске и остановка.

use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{self, BufReader, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    time::Duration,
};

use pepe_lib::{
    chat::{self, Chat, ChatThreadInput, ChatUpdate, MAX_OUTPUT_LINE, prepare, read},
    infra::{panics, process, util},
    platform::ensure_private_dir,
};
use pepe_ui::text::Phrase;
use serde_json::Value;

use super::{ChatEvent, ChatStart, WakeFn};
use crate::exec::work::{SubscriptionId, SubscriptionSender};

/// Сколько после конца чата ждать конца его ошибок: канал может держать фоновый потомок claude.
const STDERR_LIMIT: Duration = Duration::from_secs(1);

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
    // Стенограмма на диске нужна следующим запускам: вкладка получает текст и без неё. Файл
    // открывается сразу: потом его могут переименовать.
    let mut transcript = Transcript::open(transcript);
    let launch = prepare(command, root, session);
    let spawn_result = (launch.as_ref())
        .map_err(Clone::clone)
        .and_then(|launch| chat::spawn(launch, root, session));
    let (child, input, output, stderr) = match spawn_result {
        Ok(process) => process,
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
    let stderr_start = Arc::new(Mutex::new(Vec::new()));
    let (stderr_end, stderr_ended) = mpsc::channel();
    let thread_start = Arc::clone(&stderr_start);
    panics::spawn("ошибки чата", move || {
        process::read_start(stderr, &thread_start);
        // Ошибка значит, что конца уже не ждут.
        let _ = stderr_end.send(());
    });
    let mut send_update = |update: ChatUpdate| {
        if let ChatUpdate::Appended(text) = &update {
            transcript.append(text);
        }
        send_event(ChatEvent::Update(update));
    };
    let mut is_message_open = false;
    for (line, is_truncated) in util::lines(BufReader::new(output), MAX_OUTPUT_LINE) {
        if is_truncated {
            let notice = Phrase::LineSkipped(MAX_OUTPUT_LINE >> 20).to_string();
            let start = line_start(&mut is_message_open);
            send_update(ChatUpdate::Appended(format!("{start}[pepe] {notice}\n")));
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
    let _ = stderr_ended.recv_timeout(STDERR_LIMIT);
    let stderr_bytes =
        std::mem::take(&mut *stderr_start.lock().unwrap_or_else(PoisonError::into_inner));
    let stderr_text = String::from_utf8_lossy(&stderr_bytes);
    if !stderr_text.trim().is_empty() {
        let start = line_start(&mut is_message_open);
        send_update(ChatUpdate::Appended(format!(
            "{start}[claude] {}\n",
            stderr_text.trim()
        )));
    }
}

/// Чем начать служебную строку: оборванный ответ (`is_message_open`) кончается без перевода строки.
fn line_start(is_message_open: &mut bool) -> &'static str {
    match std::mem::take(is_message_open) {
        true => "\n",
        false => "",
    }
}

/// Стенограмма чата, в которую дописывают; `None` - файл не открылся или не пишется, о чём сказано
/// в журнале.
struct Transcript<'a> {
    path: &'a Path,
    file: Option<fs::File>,
}

impl<'a> Transcript<'a> {
    fn open(path: &'a Path) -> Self {
        let file = OpenOptions::new().append(true).open(path);

        Transcript {
            path,
            file: file.map_err(|error| Self::log_failure(path, &error)).ok(),
        }
    }

    fn append(&mut self, text: &str) {
        if let Some(file) = &mut self.file
            && let Err(error) = file.write_all(text.as_bytes())
        {
            Self::log_failure(self.path, &error);
            self.file = None;
        }
    }

    fn log_failure(path: &Path, error: &io::Error) {
        log!("стенограмма {} не пишется: {error}", path.display());
    }
}

/// Создаёт стенограмму нового чата в каталоге `home`: имя файла - номер новой сессии, первая
/// строка - `title`, вторая - номер сессии.
pub(super) fn create_transcript(home: &Path, title: &str) -> Result<PathBuf, String> {
    let session = chat::new_session_id()?;
    let transcript = home.join(format!("{session}.md"));
    let start = format!("{title}\n{}", chat::session_line(&session));
    // Переписка доступна только владельцу.
    let result = ensure_private_dir(home).and_then(|()| match util::create_private(&transcript) {
        Ok(mut file) => file.write_all(start.as_bytes()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    });

    result
        .map(|()| transcript.clone())
        .map_err(|error| format!("{}: {error}", transcript.display()))
}

/// Сохранённые чаты каталога `home`: путь стенограммы и первая реплика, новые сверху. Каталога нет -
/// чатов ещё не было.
pub(crate) fn saved_chats(home: &Path) -> Result<Vec<(PathBuf, String)>, String> {
    let files = match fs::read_dir(home) {
        Ok(files) => files,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            let (path, error) = (&home.display(), &error);

            return Err(Phrase::NotRead { path, error }.to_string());
        }
    };
    let mut chats: Vec<_> = (files.flatten())
        .filter_map(|file| {
            let metadata = file.metadata().ok().filter(fs::Metadata::is_file)?;

            Some((metadata.modified().ok()?, file.path()))
        })
        .collect();
    chats.sort_by(|one, other| other.cmp(one));

    Ok((chats.into_iter())
        .filter_map(|(_, path)| Some((path.clone(), chat::first_line(&path)?)))
        .collect())
}

#[cfg(test)]
mod tests {
    use pepe_lib::{
        infra::util::{TempDir, write_program},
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
        let start = fs::read_to_string(&transcript).unwrap();
        let session = transcript.file_stem().unwrap().to_str().unwrap();
        assert_eq!(start, format!("привет\n{}", chat::session_line(session)));
    }

    /// Чат с программой `script` вместо claude и что от него пришло.
    fn run_script(state: &Path, script: &str) -> (ChatStart, Vec<ChatUpdate>) {
        let program = state.join("claude");
        write_program(&program, script);
        let start = ChatStart {
            command: program.display().to_string(),
            root: state.to_owned(),
            session: "00000000-0000-0000-0000-000000000000".into(),
            transcript: create_transcript(&state.join("chats"), "привет").unwrap(),
        };
        let updates = Mutex::new(Vec::new());
        let (_chat, pipes) = Chat::new();
        run(&start, pipes, &|event| {
            if let ChatEvent::Update(update) = event {
                updates.lock().unwrap().push(update);
            }
        });

        (start, updates.into_inner().unwrap())
    }

    /// Стенограмму переименовали до первого слова claude: оно дописано в тот же файл.
    #[test]
    fn transcript_moved_before_the_first_word_gets_it() {
        let state = TempDir::new("chat-moved");
        let script = format!(
            "for file in '{0}'/chats/*.md; do mv \"$file\" '{0}/moved.md'; done; echo причина >&2",
            state.display()
        );
        let (start, updates) = run_script(&state, &script);
        assert_eq!(updates.len(), 1, "{updates:?}");
        assert!(!start.transcript.exists());
        let moved_transcript = fs::read_to_string(state.join("moved.md")).unwrap();
        assert!(
            moved_transcript.starts_with("привет\n") && moved_transcript.contains("причина"),
            "{moved_transcript}"
        );
    }

    /// Канал ошибок держит фоновый потомок claude: чат кончается, не дожидаясь его.
    #[test]
    fn chat_ends_without_the_children_that_hold_its_errors() {
        let state = TempDir::new("chat-child");
        let ended_mark = state.join("ended");
        let script = format!(
            "echo причина >&2; (sleep 20; : > '{}') >/dev/null &",
            ended_mark.display()
        );
        let (_, updates) = run_script(&state, &script);
        assert!(!ended_mark.exists(), "чат ждал потомка");
        assert!(
            matches!(&updates[..], [ChatUpdate::Appended(text)] if text.contains("причина")),
            "{updates:?}"
        );
    }

    /// Диск полон: дальше в файл не пишется, а чат идёт.
    #[test]
    fn full_disk_stops_only_the_transcript() {
        let mut transcript = Transcript::open(Path::new("/dev/full"));
        assert!(transcript.file.is_some());
        transcript.append("раз");
        assert!(transcript.file.is_none());
        transcript.append("два");
    }

    /// Ответ оборвался посреди строки: слова об этом стоят на своей.
    #[test]
    fn notes_after_a_cut_answer_start_a_line() {
        let state = TempDir::new("chat-cut");
        let delta =
            r#"{"type":"stream_event","event":{"delta":{"type":"text_delta","text":"раз"}}}"#;
        let script = format!("echo '{delta}'; echo причина >&2; exit 1");
        let (start, _) = run_script(&state, &script);
        let transcript = fs::read_to_string(start.transcript).unwrap();
        let lines: Vec<&str> = transcript.lines().collect();
        assert!(
            lines.iter().any(|line| line.ends_with("раз")),
            "{transcript}"
        );
        assert!(lines.contains(&"[claude] причина"), "{transcript}");
    }

    #[test]
    fn unread_directory_of_chats_is_an_error_and_a_missing_one_is_empty() {
        let state = TempDir::new("chat-saved");
        assert_eq!(saved_chats(&state.join("нет")), Ok(Vec::new()));
        let file = state.join("файл");
        fs::write(&file, "").unwrap();
        let error = saved_chats(&file).unwrap_err();
        assert!(error.contains(&file.display().to_string()), "{error}");
    }
}
