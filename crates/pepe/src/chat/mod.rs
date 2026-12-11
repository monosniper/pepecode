//! Чат с Claude Code: дочерний процесс `claude` в потоковом режиме. Его события становятся
//! текстом стенограммы: он дописывается в файл и уходит `Talk` ответами потока чата.

pub(crate) mod chats;
pub(crate) mod msg;
pub(crate) mod view;

use std::{
    collections::{HashMap, VecDeque},
    fmt,
    fs::{self, OpenOptions},
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver, Sender},
    },
};

use serde_json::{Value, json};

use crate::app::Reply;
use crate::app::ask::Pending;
use crate::chat::msg::{ChatUpdate, Launch, TalkMsg};
use crate::text::{Phrase, Text, t};

/// Начало первой строки стенограммы: за ним каталог, в котором работает чат.
pub const TITLE: &str = "# Claude: ";
/// Наибольшая длина пояснения к вызову инструмента, в символах.
const BRIEF: usize = 160;

/// Предел строки вывода claude (одного события JSON), байт: длиннее - пропускается с пометкой
/// в стенограмме.
const LINE: u64 = 64 << 20;

/// Чаты Claude: работающие и ждущие своей стенограммы, запросы разрешений, строка сообщения.
#[derive(Debug, Default)]
pub(crate) struct Talk {
    /// Чаты по путям стенограмм.
    chats: HashMap<PathBuf, Talking>,
    /// Новые чаты, ждущие открытия своей стенограммы: каталог и первое сообщение.
    waiting: HashMap<PathBuf, (PathBuf, String)>,
    permits: VecDeque<PermissionRequest>,
    /// Вопросы к `Need` (есть ли Claude Code) и к `Prompt`: строка сообщения или список
    /// сохранённых чатов в панели (`true`).
    asked: Pending<bool>,
    /// Первые строки открытых стенограмм с номером текста (копия `Opened`/`Edited`).
    heads: HashMap<PathBuf, (u64, String)>,
    /// Показанный путь (копия `Shown`).
    shown: Option<PathBuf>,
    /// Подпись `Chatting` стоит: хоть один чат занят ходом.
    busy: bool,
}

/// Чат стенограммы: процесс, число ходов, которых он не закончил, и сообщения, ждущие запуска
/// процесса (`None` - процесс запущен).
#[derive(Debug)]
struct Talking {
    chat: Chat,
    turns: usize,
    queued: Option<Vec<String>>,
}

/// Запрос разрешения от чата.
#[derive(Debug)]
struct PermissionRequest {
    /// Стенограмма чата.
    script: PathBuf,
    /// Номер запроса.
    id: String,
    /// Вопрос.
    about: String,
    /// Входные данные вызова.
    input: Value,
}

/// Чат у `Talk`: ввод процесса и сам процесс, который завершается вместе с чатом.
pub(crate) struct Chat {
    /// Строки для ввода процесса: их пишет отдельный поток.
    input: Sender<String>,
    process: Arc<Mutex<Process>>,
}

/// Процесс чата: поток его ещё запускает, он идёт, чат закрыт.
enum Process {
    Starting,
    Running(Child),
    Closed,
}

/// Что получает поток чата: строки ввода и место процесса.
pub(crate) struct Feed {
    lines: Receiver<String>,
    process: Arc<Mutex<Process>>,
}

impl fmt::Debug for Chat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let process = self.process.lock().unwrap_or_else(PoisonError::into_inner);
        let state = match *process {
            Process::Starting => "starting",
            Process::Running(_) => "running",
            Process::Closed => "closed",
        };

        f.debug_struct("Chat").field("process", &state).finish()
    }
}

/// Готовит запуск `claude` командой `command` (`process::command`) в каталоге `root`
/// для сессии `session`: ищет программу и запись сессии на диске, поэтому вызывается из фонового
/// потока.
pub fn prepare(command: &str, root: &Path, session: &str) -> Result<Launch, String> {
    let home = crate::platform::home().ok_or(t(Text::NoHome))?;
    let words = crate::infra::process::command(command, &home)?;
    let resume = recorded(root, session).is_some_and(|file| file.exists());

    Ok(Launch {
        command: command.to_owned(),
        words,
        resume,
    })
}

/// Запускает готовый `launch` в каталоге `root`. Сессия `session` продолжается, если Claude Code
/// её уже записал, иначе начинается.
fn spawn(
    launch: &Launch,
    root: &Path,
    session: &str,
) -> Result<(Child, ChildStdin, ChildStdout, ChildStderr), String> {
    let mut words = launch.words.iter();
    let program = words.next().ok_or(t(Text::EmptyClaudeCommand))?;
    let stream = [
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
    ];
    let shown = [
        "--include-partial-messages",
        "--include-hook-events",
        "--replay-user-messages",
    ];
    let mut process = Command::new(program);
    // Своя группа процессов: с чатом завершаются и программы, запущенные им.
    let mut process = crate::platform::own_group(&mut process)
        .args(words)
        .args(["-p", "--verbose", "--permission-prompt-tool", "stdio"])
        .args(stream)
        .args(shown)
        .args([
            if launch.resume {
                "--resume"
            } else {
                "--session-id"
            },
            session,
        ])
        .current_dir(root)
        // С ключом API чат шёл бы мимо подписки.
        .env_remove("ANTHROPIC_API_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            Phrase::NotStarted {
                program: &launch.command,
                error: &error,
            }
            .to_string()
        })?;
    let pipes = (
        process.stdin.take(),
        process.stdout.take(),
        process.stderr.take(),
    );
    let (Some(input), Some(output), Some(errors)) = pipes else {
        crate::infra::process::end(process);

        return Err(t(Text::ClaudeNoPipes).into());
    };

    Ok((process, input, output, errors))
}

impl Chat {
    /// Чат и то, что получает его поток.
    pub(crate) fn new() -> (Chat, Feed) {
        let (input, lines) = mpsc::channel();
        let process = Arc::new(Mutex::new(Process::Starting));
        let feed = Feed {
            lines,
            process: process.clone(),
        };

        (Chat { input, process }, feed)
    }

    /// Отправляет сообщение пользователя.
    pub fn send_user_message(&self, text: &str) {
        let message = json!({"role": "user", "content": text});
        self.send(json!({"type": "user", "message": message, "parent_tool_use_id": null, "session_id": ""}));
    }

    /// Отвечает на запрос разрешения `id`: при согласии возвращает входные данные вызова.
    pub fn answer(&self, id: &str, input: Option<Value>) {
        let verdict = match input {
            Some(input) => json!({"behavior": "allow", "updatedInput": input}),
            None => {
                json!({"behavior": "deny", "message": t(Text::UserDenied), "interrupt": false})
            }
        };
        let response = json!({"subtype": "success", "request_id": id, "response": verdict});
        self.send(json!({"type": "control_response", "response": response}));
    }

    fn send(&self, message: Value) {
        // Ошибка означает, что процесс завершился: об этом сообщит событие `Ended`.
        let _ = self.input.send(message.to_string());
    }
}

impl Drop for Chat {
    fn drop(&mut self) {
        // Чат не работает без своей вкладки.
        let mut process = self.process.lock().unwrap_or_else(PoisonError::into_inner);
        if let Process::Running(child) = std::mem::replace(&mut *process, Process::Closed) {
            crate::infra::process::end(child);
        }
    }
}

/// Поток чата стенограммы `script`: готовит запуск команды `command` в каталоге `root` для сессии
/// `session`, запускает процесс (`Launched`) и отдаёт `Talk` его события (`Update`), последним -
/// `Ended`. Чат, закрытый до запуска процесса, процесс сразу завершает.
pub(crate) fn run(
    feed: Feed,
    (command, root, session): (String, PathBuf, String),
    script: PathBuf,
    reply: Reply<Talk>,
) {
    let launch = prepare(&command, &root, &session);
    let started = (launch.as_ref())
        .map_err(Clone::clone)
        .and_then(|launch| spawn(launch, &root, &session));
    let (child, input, output, errors) = match started {
        Ok(started) => started,
        Err(error) => {
            let launch = Err(error);
            return reply.last(TalkMsg::Launched { script, launch });
        }
    };
    {
        let mut process = feed.process.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*process, Process::Closed) {
            crate::infra::process::end(child);
            return reply.end();
        }
        *process = Process::Running(child);
    }
    let script = &script;
    reply.send(TalkMsg::Launched {
        script: script.clone(),
        launch,
    });
    write(input, feed.lines);
    let said = crate::infra::guard::spawn("ошибки чата", move || complaint(errors));
    // Стенограмма на диске - копия для следующих запусков: вкладка получит текст и так. Файл
    // открывается при первой удачной попытке и держится до конца потока.
    let mut file: Option<fs::File> = None;
    let mut tell = |told: ChatUpdate| {
        if let ChatUpdate::Appended(text) = &told {
            if file.is_none() {
                file = OpenOptions::new().append(true).open(script).ok();
            }
            if let Some(file) = &mut file {
                let _ = file.write_all(text.as_bytes());
            }
        }
        reply.send(TalkMsg::Update(script.clone(), told));
    };
    let mut open = false;
    for (line, cut) in crate::infra::util::lines(BufReader::new(output), LINE) {
        if cut {
            let skipped = Phrase::LineSkipped(LINE >> 20);
            tell(ChatUpdate::Appended(format!("[pepe] {skipped}\n")));
            continue;
        }
        let Ok(event) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let (text, told) = read(&mut open, &event);
        if !text.is_empty() {
            tell(ChatUpdate::Appended(text));
        }
        told.into_iter().for_each(&mut tell);
    }
    // То, чем claude объясняет отказ запуска: без этого чат завершался бы молча.
    let said = said.join().unwrap_or_default();
    if !said.trim().is_empty() {
        tell(ChatUpdate::Appended(format!("[claude] {}\n", said.trim())));
    }
    reply.last(TalkMsg::Update(script.clone(), ChatUpdate::Ended));
}

/// Строки `lines` уходят во ввод процесса отдельным потоком: запись прекращается, когда чат
/// закрыт или процесс перестал читать.
fn write(mut input: ChildStdin, lines: Receiver<String>) {
    crate::infra::guard::spawn("ввод чата", move || {
        let sent = |line: String| {
            writeln!(input, "{line}")
                .and_then(|()| input.flush())
                .is_ok()
        };
        lines.into_iter().all(sent);
    });
}

/// Вывод ошибок процесса: первые 64 КБ; остальное дочитывается в никуда - закрытый канал уронил
/// бы claude на записи.
fn complaint(mut errors: ChildStderr) -> String {
    let mut said = Vec::new();
    let _ = (&mut errors).take(64 << 10).read_to_end(&mut said);
    let _ = std::io::copy(&mut errors, &mut std::io::sink());

    String::from_utf8_lossy(&said).into_owned()
}

/// Файл, в который Claude Code записывает сессию `session`, начатую в каталоге `root`:
/// `~/.claude/projects/<каталог, где всё, кроме латинских букв и цифр, заменено на ->`.
fn recorded(root: &Path, session: &str) -> Option<PathBuf> {
    let project = root
        .to_string_lossy()
        .replace(|sign: char| !sign.is_ascii_alphanumeric(), "-");
    let sessions = crate::platform::home()?
        .join(".claude/projects")
        .join(project);

    Some(sessions.join(format!("{session}.jsonl")))
}

/// Номер новой сессии: случайный UUID.
pub fn session() -> Result<String, String> {
    #[cfg(test)]
    if let Some(id) = bench::session() {
        return Ok(id);
    }

    crate::platform::uuid()
}

/// Каталог стенограмм: `$XDG_STATE_HOME/pepe/chats`; считается один раз.
#[cfg(not(test))]
pub fn home() -> Option<PathBuf> {
    static HOME: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();

    HOME.get_or_init(|| Some(crate::platform::state()?.join("chats")))
        .clone()
}

/// В тестах стенограммы - во временном каталоге потока теста, номера сессий - по порядку с 1;
/// `fresh` (обстановка сценария) начинает их заново.
#[cfg(test)]
pub(crate) use bench::{fresh, home};

#[cfg(test)]
mod bench {
    use std::{cell::Cell, path::PathBuf};

    thread_local! {
        static SESSIONS: Cell<u64> = const { Cell::new(0) };
    }

    pub(crate) fn home() -> Option<PathBuf> {
        let thread = format!("{:?}", std::thread::current().id());
        let thread: String = thread.chars().filter(char::is_ascii_digit).collect();

        Some(std::env::temp_dir().join(format!("pepe-chats-{}-{thread}", std::process::id())))
    }

    pub(super) fn session() -> Option<String> {
        SESSIONS.set(SESSIONS.get() + 1);

        Some(SESSIONS.get().to_string())
    }

    /// Стенограммы и номера сессий потока теста - заново.
    pub(crate) fn fresh() {
        SESSIONS.set(0);
        if let Some(home) = home() {
            let _ = std::fs::remove_dir_all(home);
        }
    }
}

/// Текст для стенограммы и событие для окна из события `claude`. `open` - набирается ли
/// текст ответа: строка стенограммы тогда не закончена.
fn read(open: &mut bool, event: &Value) -> (String, Option<ChatUpdate>) {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    // Сообщения субагентов в стенограмму не идут: видны их вызов и итог.
    let nested = !event["parent_tool_use_id"].is_null();
    let (mut lines, mut told) = (String::new(), None);
    match (event["type"].as_str(), event["subtype"].as_str()) {
        (Some("stream_event"), _) if !nested => {
            let delta = &event["event"]["delta"];
            if delta["type"] == "text_delta" {
                *open = true;

                return (text(&delta["text"]), None);
            }
        }
        (Some("assistant"), _) if !nested => {
            let blocks = event["message"]["content"].as_array();
            let calls = blocks
                .into_iter()
                .flatten()
                .filter(|block| block["type"] == "tool_use");
            for call in calls {
                lines += &format!(
                    "[{}] {}\n",
                    text(&call["name"]),
                    tool_summary(&call["input"])
                );
            }
        }
        (Some("user"), _) => {
            if let Some(path) = event["tool_use_result"]["filePath"].as_str() {
                told = Some(ChatUpdate::FileEdited(path.into()));
            }
            let content = &event["message"]["content"];
            // Реплика, которую написал не пользователь, в стенограмму не идёт.
            let own = !nested && event["isSynthetic"] != true;
            if let (Some(said), true) = (content.as_str(), own) {
                lines += &format!("\n> {}\n\n", said.replace('\n', "\n> "));
            }
            let failed = content.as_array().into_iter().flatten();
            for failure in failed.filter(|block| block["is_error"] == true && !nested) {
                lines += &format!(
                    "{}\n",
                    Phrase::ChatRefusal(&tool_summary(&failure["content"]))
                );
            }
        }
        (Some("system"), Some("hook_response")) => {
            let said = [&event["stderr"], &event["stdout"]].map(tool_summary);
            let said = said
                .into_iter()
                .find(|said| !said.is_empty())
                .unwrap_or_default();
            let code = event["exit_code"].as_i64().unwrap_or(0);
            // В стенограмму идёт только отказ хука: успешные срабатывают на каждый вызов.
            if code != 0 {
                let hook = text(&event["hook_name"]);
                let said = &said;
                lines += &format!(
                    "{}\n",
                    Phrase::ChatHook {
                        hook: &hook,
                        code,
                        said
                    }
                );
            }
        }
        (Some("control_request"), _) if event["request"]["subtype"] == "can_use_tool" => {
            let request = &event["request"];
            let about = format!(
                "{}: {}",
                text(&request["tool_name"]),
                tool_summary(&request["input"])
            );
            lines += &format!("{}\n", Phrase::ChatPermission(&about));
            told = Some(ChatUpdate::PermissionAsked(
                text(&event["request_id"]),
                about,
                request["input"].clone(),
            ));
        }
        (Some("rate_limit_event"), _) if event["rate_limit_info"]["status"] == "rejected" => {
            lines += &format!("{}\n", t(Text::ChatLimit));
        }
        (Some("result"), _) => {
            if event["is_error"] == true {
                // Текст отказа лежит в одном из трёх полей, смотря чем кончился ход.
                let causes = [&event["result"], &event["errors"][0], &event["subtype"]];
                let cause = causes
                    .map(tool_summary)
                    .into_iter()
                    .find(|cause| !cause.is_empty());
                lines += &format!("{}\n", Phrase::ChatError(&cause.unwrap_or_default()));
            }
            lines += "\n";
            told = Some(ChatUpdate::Done);
        }
        _ => {}
    }
    if !lines.is_empty() && std::mem::take(open) {
        lines.insert(0, '\n');
    }

    (lines, told)
}

/// Короткое пояснение: главное поле входных данных инструмента либо сам текст, одной строкой.
fn tool_summary(value: &Value) -> String {
    let keys = [
        "file_path",
        "command",
        "pattern",
        "description",
        "url",
        "query",
        "prompt",
    ];
    let main = keys.iter().find_map(|key| value.get(key)?.as_str());
    let text = match (main.or(value.as_str()), value) {
        (Some(text), _) => text.to_owned(),
        // Итог инструмента бывает списком блоков текста.
        (None, Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|block| block["text"].as_str())
            .collect(),
        (None, Value::Null) => String::new(),
        (None, other) => other.to_string(),
    };
    let line = text.trim().lines().next().unwrap_or_default();
    match line.char_indices().nth(BRIEF) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_become_transcript_lines() {
        let mut open = false;
        let mut script = String::new();
        let mut told = Vec::new();
        let events = [
            json!({"type": "system", "subtype": "init", "session_id": "s"}),
            json!({"type": "user", "message": {"content": "сделай\nэто"}, "parent_tool_use_id": null}),
            json!({"type": "stream_event", "event": {"delta": {"type": "text_delta", "text": "Правлю"}}}),
            json!({"type": "stream_event", "event": {"delta": {"type": "text_delta", "text": " файл."}}}),
            json!({"type": "stream_event", "event": {"delta": {"type": "thinking_delta", "thinking": "x"}}}),
            json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "Правлю файл."}]}}),
            json!({"type": "assistant", "message": {"content": [
                {"type": "tool_use", "name": "Edit", "input": {"file_path": "/p/a.rs", "old_string": "a"}},
            ]}}),
            json!({"type": "control_request", "request_id": "r1", "request": {
                "subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "ls\n-la"},
            }}),
            json!({"type": "system", "subtype": "hook_response", "hook_name": "PostToolUse:Edit",
                "stderr": "LINT: плохо", "exit_code": 2}),
            json!({"type": "system", "subtype": "hook_response", "hook_name": "Stop", "exit_code": 0}),
            json!({"type": "user", "tool_use_result": {"filePath": "/p/a.rs"}, "message": {"content": [
                {"type": "tool_result", "content": "ok"},
            ]}}),
            json!({"type": "user", "message": {"content": [
                {"type": "tool_result", "is_error": true, "content": [{"type": "text", "text": "нельзя"}]},
            ]}}),
            json!({"type": "stream_event", "parent_tool_use_id": "t", "event": {
                "delta": {"type": "text_delta", "text": "субагент"},
            }}),
            json!({"type": "user", "isSynthetic": true, "message": {"content": "не от пользователя"}}),
            json!({"type": "result", "subtype": "error_max_turns", "is_error": true, "errors": []}),
        ];
        for event in &events {
            let (text, event) = read(&mut open, event);
            script += &text;
            told.extend(event);
        }

        assert_eq!(
            script,
            "\n> сделай\n> это\n\nПравлю файл.\n[Edit] /p/a.rs\n[нужно разрешение] Bash: ls\n\
             [хук PostToolUse:Edit, код 2] LINT: плохо\n[отказ] нельзя\n[ошибка] error_max_turns\n\n"
        );
        assert!(
            matches!(&told[0], ChatUpdate::PermissionAsked(id, about, input)
            if id == "r1" && about == "Bash: ls" && input["command"] == "ls\n-la")
        );
        assert!(matches!(&told[1], ChatUpdate::FileEdited(path) if path == Path::new("/p/a.rs")));
        assert!(matches!(told[2], ChatUpdate::Done) && told.len() == 3);
    }

    #[test]
    fn brief_is_one_short_line() {
        assert_eq!(tool_summary(&json!({"other": 1})), "{\"other\":1}");
        assert_eq!(tool_summary(&Value::Null), "");
        assert_eq!(
            tool_summary(&json!("я".repeat(BRIEF + 5))).chars().count(),
            BRIEF + 1
        );
    }

    #[test]
    fn recorded_session_lies_in_the_project_folder_of_claude() {
        let file = recorded(Path::new("/var/www/мой.проект"), "id").unwrap();
        assert!(file.ends_with(".claude/projects/-var-www-----------/id.jsonl"));
    }
}
