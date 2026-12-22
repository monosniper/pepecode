//! Протокол чата с Claude Code: запуск процесса `claude` в потоковом режиме, сообщения ему и разбор
//! его событий в текст стенограммы.

use std::{
    ffi::OsString,
    fmt, fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver, Sender},
    },
};

use serde_json::{Value, json};

use crate::text::{Phrase, UiText, t};

/// Что произошло в чате.
#[derive(Debug)]
pub enum ChatUpdate {
    /// Текст, дописанный в стенограмму.
    Appended(String),
    /// Claude изменил файл по этому пути.
    FileEdited(PathBuf),
    /// Claude просит разрешения на вызов инструмента: номер запроса, вопрос для строки статуса
    /// и входные данные вызова, которые возвращаются с согласием.
    PermissionAsked(String, String, Value),
    /// Ход окончен.
    Done,
    /// Процесс завершился.
    Ended,
}

/// Готовый запуск чата: команда из настроек, её слова с полным путём программы и продолжается
/// ли записанная сессия.
#[derive(Debug)]
pub struct ChatCommand {
    pub command: String,
    pub words: Vec<OsString>,
    pub resume: bool,
}

/// Начало первой строки стенограммы: за ним каталог, в котором работает чат.
pub const TITLE: &str = "# Claude: ";

/// Наибольшая длина пояснения к вызову инструмента, в символах.
const MAX_TOOL_SUMMARY: usize = 160;

/// Предел строки вывода claude (одного события JSON), байт: длиннее - пропускается с пометкой
/// в стенограмме.
pub const MAX_OUTPUT_LINE: u64 = 64 << 20;

/// Чат у `ClaudeChats`: ввод процесса и сам процесс, который завершается вместе с чатом.
pub struct Chat {
    /// Строки для ввода процесса: их пишет отдельный поток.
    input: Sender<String>,
    process: Arc<Mutex<Process>>,
}

/// Процесс чата: поток его ещё запускает, он идёт, чат закрыт.
pub enum Process {
    Starting,
    Running(Child),
    Closed,
}

/// Что получает поток чата: строки ввода и место процесса.
pub struct ChatThreadInput {
    pub lines: Receiver<String>,
    pub process: Arc<Mutex<Process>>,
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
pub fn prepare(command: &str, root: &Path, session: &str) -> Result<ChatCommand, String> {
    let home = crate::platform::home().ok_or(t(UiText::NoHome))?;
    let words = crate::infra::process::command(command, &home)?;
    let resume = session_file(root, session).is_some_and(|file| file.exists());

    Ok(ChatCommand {
        command: command.to_owned(),
        words,
        resume,
    })
}

/// Запускает готовый `launch` в каталоге `root`. Сессия `session` продолжается, если Claude Code
/// её уже записал, иначе начинается.
pub fn spawn(
    launch: &ChatCommand,
    root: &Path,
    session: &str,
) -> Result<(Child, ChildStdin, ChildStdout, ChildStderr), String> {
    let mut words = launch.words.iter();
    let program = words.next().ok_or(t(UiText::EmptyClaudeCommand))?;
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

        return Err(t(UiText::ClaudeNoPipes).into());
    };

    Ok((process, input, output, errors))
}

impl Chat {
    /// Чат и то, что получает его поток.
    pub fn new() -> (Chat, ChatThreadInput) {
        let (input, lines) = mpsc::channel();
        let process = Arc::new(Mutex::new(Process::Starting));
        let feed = ChatThreadInput {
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
                json!({"behavior": "deny", "message": t(UiText::UserDenied), "interrupt": false})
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

/// Строки `lines` уходят во ввод процесса отдельным потоком: запись прекращается, когда чат
/// закрыт или процесс перестал читать.
pub fn write(mut input: ChildStdin, lines: Receiver<String>) {
    crate::infra::panics::spawn("ввод чата", move || {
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
pub fn read_stderr(mut errors: ChildStderr) -> String {
    let mut said = Vec::new();
    let _ = (&mut errors).take(64 << 10).read_to_end(&mut said);
    let _ = std::io::copy(&mut errors, &mut std::io::sink());

    String::from_utf8_lossy(&said).into_owned()
}

/// Файл, в который Claude Code записывает сессию `session`, начатую в каталоге `root`:
/// `~/.claude/projects/<каталог, где всё, кроме латинских букв и цифр, заменено на ->`.
fn session_file(root: &Path, session: &str) -> Option<PathBuf> {
    let project = root
        .to_string_lossy()
        .replace(|sign: char| !sign.is_ascii_alphanumeric(), "-");
    let sessions = crate::platform::home()?
        .join(".claude/projects")
        .join(project);

    Some(sessions.join(format!("{session}.jsonl")))
}

/// Номер новой сессии: случайный UUID.
pub fn new_session_id() -> Result<String, String> {
    #[cfg(feature = "tests")]
    if let Some(id) = bench::session() {
        return Ok(id);
    }

    crate::platform::uuid()
}

/// Каталог стенограмм: `$XDG_STATE_HOME/pepe/chats`; считается один раз.
#[cfg(not(feature = "tests"))]
pub fn transcripts_dir() -> Option<PathBuf> {
    static HOME: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();

    HOME.get_or_init(|| Some(crate::platform::state()?.join("chats")))
        .clone()
}

/// В тестах стенограммы - во временном каталоге потока теста, номера сессий - по порядку с 1;
/// `fresh` (начальное состояние сценария) начинает их заново.
#[cfg(feature = "tests")]
pub use bench::{fresh, transcripts_dir};

#[cfg(feature = "tests")]
mod bench {
    use std::{cell::Cell, path::PathBuf};

    thread_local! {
        static SESSIONS: Cell<u64> = const { Cell::new(0) };
    }

    pub fn transcripts_dir() -> Option<PathBuf> {
        let thread = format!("{:?}", std::thread::current().id());
        let thread: String = thread.chars().filter(char::is_ascii_digit).collect();

        Some(std::env::temp_dir().join(format!("pepe-chats-{}-{thread}", std::process::id())))
    }

    pub fn session() -> Option<String> {
        SESSIONS.set(SESSIONS.get() + 1);

        Some(SESSIONS.get().to_string())
    }

    /// Стенограммы и номера сессий потока теста - заново.
    pub fn fresh() {
        SESSIONS.set(0);
        if let Some(home) = transcripts_dir() {
            let _ = std::fs::remove_dir_all(home);
        }
    }
}

/// Предел начала стенограммы, где ищется первая реплика, байт.
pub const MAX_FIRST_LINE_SEARCH: u64 = 64 << 10;

/// Первая реплика стенограммы `path`: строка `> ` в первых `MAX_FIRST_LINE_SEARCH` байтах.
pub fn first_line(path: &Path) -> Option<String> {
    let head = BufReader::new(fs::File::open(path).ok()?.take(MAX_FIRST_LINE_SEARCH));

    (head.lines().map_while(Result::ok)).find_map(|line| line.strip_prefix("> ").map(str::to_owned))
}

/// Текст для стенограммы и событие для окна из события `claude`. `open` - набирается ли
/// текст ответа: строка стенограммы тогда не закончена.
pub fn read(open: &mut bool, event: &Value) -> (String, Option<ChatUpdate>) {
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
            lines += &format!("{}\n", t(UiText::ChatLimit));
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
    match line.char_indices().nth(MAX_TOOL_SUMMARY) {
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
        let mut transcript = String::new();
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
            transcript += &text;
            told.extend(event);
        }

        assert_eq!(
            transcript,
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
            tool_summary(&json!("я".repeat(MAX_TOOL_SUMMARY + 5)))
                .chars()
                .count(),
            MAX_TOOL_SUMMARY + 1
        );
    }

    #[test]
    fn first_line_is_looked_for_only_near_the_start() {
        let place = crate::infra::util::TempDir::new("chathead");
        let transcript = place.join("a.md");
        fs::write(&transcript, "# Claude: a\n\n> привет\n").unwrap();
        assert_eq!(first_line(&transcript).as_deref(), Some("привет"));
        let far = format!("{}\n> поздно\n", "x".repeat(MAX_FIRST_LINE_SEARCH as usize));
        fs::write(&transcript, far).unwrap();
        assert_eq!(first_line(&transcript), None);
    }

    #[test]
    fn recorded_session_lies_in_the_project_folder_of_claude() {
        let file = session_file(Path::new("/var/www/мой.проект"), "id").unwrap();
        assert!(file.ends_with(".claude/projects/-var-www-----------/id.jsonl"));
    }
}
