//! Протокол чата с Claude Code: запускает процесс `claude` в потоковом режиме, шлёт ему сообщения и
//! переводит его события в текст стенограммы.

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
    /// Claude просит разрешения вызвать инструмент: номер запроса, вопрос для строки статуса и
    /// входные данные вызова, которые при согласии возвращаются обратно.
    PermissionAsked(String, String, Value),
    Done,
    /// Процесс `claude` завершился.
    Ended,
}

/// Всё нужное для запуска чата: команда из настроек, её слова с полным путём программы и признак,
/// что продолжается уже записанная сессия.
#[derive(Debug)]
pub struct ChatCommand {
    pub command: String,
    pub words: Vec<OsString>,
    pub resume: bool,
}

/// Начало первой строки стенограммы; после него стоит каталог, в котором работает чат.
pub const TITLE: &str = "# Claude: ";

/// Вокруг номера сессии во второй строке стенограммы. По нему чат продолжается и тогда, когда файл
/// переименован.
const SESSION_MARKS: (&str, &str) = ("<!-- session ", " -->");

/// Вторая строка стенограммы: номер сессии `session`.
pub fn session_line(session: &str) -> String {
    format!("{}{session}{}\n", SESSION_MARKS.0, SESSION_MARKS.1)
}

/// Номер сессии из строки стенограммы `line`.
pub fn session_of(line: &str) -> Option<&str> {
    let (before, after) = SESSION_MARKS;

    line.trim_end().strip_prefix(before)?.strip_suffix(after)
}

/// Наибольшая длина пояснения к вызову инструмента, в символах.
const MAX_TOOL_SUMMARY: usize = 160;

/// Предел строки вывода claude (одного события JSON) в байтах. Более длинная строка пропускается, а
/// в стенограмме остаётся пометка.
pub const MAX_OUTPUT_LINE: u64 = 64 << 20;

/// Чат, которым владеет `ClaudeChats`: очередь ввода и сам процесс. Процесс завершается вместе с
/// чатом.
pub struct Chat {
    input: Sender<String>,
    process: Arc<Mutex<Process>>,
}

/// Состояние процесса чата: поток его ещё запускает, он работает или чат уже закрыт.
pub enum Process {
    Starting,
    Running(Child),
    Closed,
}

/// Что получает поток чата: строки для ввода процесса и ячейка, куда он положит запущенный процесс.
pub struct ChatThreadInput {
    pub lines: Receiver<String>,
    /// Ответы, которые процессу даёт сам поток чата.
    pub replies: Sender<String>,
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

/// Готовит запуск `claude` командой `command` в каталоге `root` для сессии `session`. Ищет на диске
/// программу и запись сессии, поэтому вызывается из фонового потока.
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

/// Запускает `chat_command` в каталоге `root`. Сессия `session` продолжается, если Claude Code её
/// уже записал, иначе начинается новая.
pub fn spawn(
    chat_command: &ChatCommand,
    root: &Path,
    session: &str,
) -> Result<(Child, ChildStdin, ChildStdout, ChildStderr), String> {
    let mut words = chat_command.words.iter();
    let program = words.next().ok_or(t(UiText::EmptyClaudeCommand))?;
    let stream_arguments = [
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
    ];
    let event_arguments = [
        "--include-partial-messages",
        "--include-hook-events",
        "--replay-user-messages",
    ];
    let mut command = Command::new(program);
    // Процесс запускается в своей группе, чтобы вместе с чатом завершались и запущенные им
    // программы.
    let mut process = crate::platform::own_group(&mut command)
        .args(words)
        .args(["-p", "--verbose", "--permission-prompt-tool", "stdio"])
        .args(stream_arguments)
        .args(event_arguments)
        .args([
            if chat_command.resume {
                "--resume"
            } else {
                "--session-id"
            },
            session,
        ])
        .current_dir(root)
        // С ключом API чат оплачивался бы по ключу, а не по подписке.
        .env_remove("ANTHROPIC_API_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            Phrase::NotStarted {
                program: &chat_command.command,
                error: &error,
            }
            .to_string()
        })?;
    let pipes = (
        process.stdin.take(),
        process.stdout.take(),
        process.stderr.take(),
    );
    let (Some(input), Some(output), Some(error_output)) = pipes else {
        crate::infra::process::end(process);

        return Err(t(UiText::ClaudeNoPipes).into());
    };

    Ok((process, input, output, error_output))
}

impl Chat {
    /// Создаёт чат и данные для его потока.
    pub fn new() -> (Chat, ChatThreadInput) {
        let (input, lines) = mpsc::channel();
        let process = Arc::new(Mutex::new(Process::Starting));
        let thread_input = ChatThreadInput {
            lines,
            replies: input.clone(),
            process: process.clone(),
        };

        (Chat { input, process }, thread_input)
    }

    pub fn send_user_message(&self, text: &str) {
        let message = json!({"role": "user", "content": text});
        self.send(json!({"type": "user", "message": message, "parent_tool_use_id": null, "session_id": ""}));
    }

    /// Отвечает на запрос разрешения `id`: при согласии возвращает входные данные вызова.
    pub fn answer(&self, id: &str, input: Option<Value>) {
        let verdict = match input {
            Some(input) => json!({"behavior": "allow", "updatedInput": input}),
            None => denial(t(UiText::UserDenied)),
        };
        self.send(permission_answer(id, verdict));
    }

    fn send(&self, message: Value) {
        // Ошибка означает, что процесс завершился: об этом сообщит событие `Ended`.
        let _ = self.input.send(message.to_string());
    }
}

fn denial(reason: &str) -> Value {
    json!({"behavior": "deny", "message": reason, "interrupt": false})
}

/// Ответ на запрос разрешения `id`.
fn permission_answer(id: &str, verdict: Value) -> Value {
    let response = json!({"subtype": "success", "request_id": id, "response": verdict});

    json!({"type": "control_response", "response": response})
}

/// Что сделать вместо события, строка которого длиннее `MAX_OUTPUT_LINE`: `head` - её начало.
/// Конец хода освобождает чат, а запрос разрешения получает отказ с причиной `reason` - его текст
/// для процесса возвращается вторым.
pub fn skipped_event(head: &[u8], reason: &str) -> (Option<ChatUpdate>, Option<String>) {
    /// Вид и номер события стоят в начале строки.
    const HEAD_LEN: usize = 4096;
    let head = String::from_utf8_lossy(&head[..head.len().min(HEAD_LEN)]);
    let field = |name: &str| {
        let (_, value) = head.split_once(&format!("\"{name}\":"))?;
        let (value, _) = value.trim_start().strip_prefix('"')?.split_once('"')?;

        Some(value)
    };
    match field("type") {
        Some("result") => (Some(ChatUpdate::Done), None),
        Some("control_request") => {
            let answer = field("request_id").map(|id| permission_answer(id, denial(reason)));

            (None, answer.map(|answer| answer.to_string()))
        }
        _ => (None, None),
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

/// Запускает поток, который пишет строки `lines` во ввод процесса. Он прекращает писать, когда чат
/// закрыт или процесс перестал читать.
pub fn write(mut input: ChildStdin, lines: Receiver<String>) {
    crate::infra::panics::spawn("ввод чата", move || {
        let send_line = |line: String| {
            writeln!(input, "{line}")
                .and_then(|()| input.flush())
                .is_ok()
        };
        lines.into_iter().all(send_line);
    });
}

/// Файл, в который Claude Code записывает сессию `session`, начатую в каталоге `root`:
/// `projects/<каталог, где всё, кроме латинских букв и цифр, заменено на ->` в каталоге Claude Code:
/// `$CLAUDE_CONFIG_DIR` или `~/.claude`.
fn session_file(root: &Path, session: &str) -> Option<PathBuf> {
    let config = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|directory| !directory.is_empty());
    let config = match config {
        Some(directory) => PathBuf::from(directory),
        None => crate::platform::home()?.join(".claude"),
    };
    let project = root
        .to_string_lossy()
        .replace(|char: char| !char.is_ascii_alphanumeric(), "-");
    let sessions = config.join("projects").join(project);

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

/// Каталог стенограмм `$XDG_STATE_HOME/pepe/chats`; вычисляется один раз.
#[cfg(not(feature = "tests"))]
pub fn transcripts_dir() -> Option<PathBuf> {
    static TRANSCRIPTS_DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();

    TRANSCRIPTS_DIR
        .get_or_init(|| Some(crate::platform::state()?.join("chats")))
        .clone()
}

/// В тестах стенограммы лежат во временном каталоге потока теста, а номера сессий начинаются с 1 и
/// идут по порядку. `fresh` готовит начальное состояние сценария: удаляет стенограммы и начинает
/// номера заново.
#[cfg(feature = "tests")]
pub use bench::{fresh, transcripts_dir};

#[cfg(feature = "tests")]
mod bench {
    use std::{cell::Cell, fs, path::PathBuf};

    /// Каталог стенограмм потока: удаляется вместе с ним.
    struct TranscriptsDir(PathBuf);

    impl TranscriptsDir {
        fn new() -> Self {
            let thread_id = format!("{:?}", std::thread::current().id());
            let thread_id: String = thread_id.chars().filter(char::is_ascii_digit).collect();
            let name = format!("pepe-chats-{}-{thread_id}", std::process::id());

            TranscriptsDir(std::env::temp_dir().join(name))
        }

        fn remove(&self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl Drop for TranscriptsDir {
        fn drop(&mut self) {
            self.remove();
        }
    }

    thread_local! {
        static SESSIONS: Cell<u64> = const { Cell::new(0) };
        static TRANSCRIPTS_DIR: TranscriptsDir = TranscriptsDir::new();
    }

    pub fn transcripts_dir() -> Option<PathBuf> {
        Some(TRANSCRIPTS_DIR.with(|dir| dir.0.clone()))
    }

    pub fn session() -> Option<String> {
        SESSIONS.set(SESSIONS.get() + 1);

        Some(SESSIONS.get().to_string())
    }

    pub fn fresh() {
        SESSIONS.set(0);
        TRANSCRIPTS_DIR.with(TranscriptsDir::remove);
    }
}

/// Сколько первых байтов стенограммы просматривается в поисках первой реплики.
pub const MAX_FIRST_LINE_SEARCH: u64 = 64 << 10;

/// Первая реплика пользователя в стенограмме `path`: строка, которая начинается с `> `, в первых
/// `MAX_FIRST_LINE_SEARCH` байтах.
pub fn first_line(path: &Path) -> Option<String> {
    let head = BufReader::new(fs::File::open(path).ok()?.take(MAX_FIRST_LINE_SEARCH));

    (head.lines().map_while(Result::ok)).find_map(|line| line.strip_prefix("> ").map(str::to_owned))
}

/// Переводит событие `claude` в текст для стенограммы и событие для окна. `is_answer_open` - текст
/// ответа ещё набирается, и последняя строка стенограммы не закончена.
pub fn read(is_answer_open: &mut bool, event: &Value) -> (String, Option<ChatUpdate>) {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    // Сообщения субагентов в стенограмму не попадают, видны только их вызов и итог.
    let is_from_subagent = !event["parent_tool_use_id"].is_null();
    let (mut lines, mut update) = (String::new(), None);
    match (event["type"].as_str(), event["subtype"].as_str()) {
        (Some("stream_event"), _) if !is_from_subagent => {
            let delta = &event["event"]["delta"];
            if delta["type"] == "text_delta" {
                *is_answer_open = true;

                return (text(&delta["text"]), None);
            }
        }
        (Some("assistant"), _) if !is_from_subagent => {
            let blocks = event["message"]["content"].as_array();
            let calls = blocks
                .into_iter()
                .flatten()
                .filter(|block| block["type"] == "tool_use");
            for call in calls {
                lines += &format!(
                    "[{}] {}\n",
                    text(&call["name"]),
                    input_summary(&call["input"])
                );
            }
        }
        (Some("user"), _) => {
            if let Some(path) = event["tool_use_result"]["filePath"].as_str() {
                update = Some(ChatUpdate::FileEdited(path.into()));
            }
            let content = &event["message"]["content"];
            // Реплика, которую написал не пользователь, в стенограмму не идёт.
            let is_from_user = !is_from_subagent && event["isSynthetic"] != true;
            if let (Some(user_text), true) = (content.as_str(), is_from_user) {
                lines += &format!("\n> {}\n\n", user_text.replace('\n', "\n> "));
            }
            let blocks = content.as_array().into_iter().flatten();
            for failure in blocks.filter(|block| block["is_error"] == true && !is_from_subagent) {
                lines += &format!(
                    "{}\n",
                    Phrase::ChatRefusal(&tool_summary(&failure["content"]))
                );
            }
        }
        (Some("system"), Some("hook_response")) => {
            let outputs = [&event["stderr"], &event["stdout"]].map(tool_summary);
            let output = outputs
                .into_iter()
                .find(|output| !output.is_empty())
                .unwrap_or_default();
            let code = event["exit_code"].as_i64().unwrap_or(0);
            // В стенограмму попадает только отказ хука: успешные хуки срабатывают на каждый вызов.
            if code != 0 {
                let hook = text(&event["hook_name"]);
                lines += &format!(
                    "{}\n",
                    Phrase::ChatHook {
                        hook: &hook,
                        code,
                        output: &output,
                    }
                );
            }
        }
        (Some("control_request"), _) if event["request"]["subtype"] == "can_use_tool" => {
            let request = &event["request"];
            let question = format!(
                "{}: {}",
                text(&request["tool_name"]),
                input_summary(&request["input"])
            );
            lines += &format!("{}\n", Phrase::ChatPermission(&question));
            lines += &whole_input(&request["input"]);
            update = Some(ChatUpdate::PermissionAsked(
                text(&event["request_id"]),
                question,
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
            update = Some(ChatUpdate::Done);
        }
        _ => {}
    }
    if !lines.is_empty() && std::mem::take(is_answer_open) {
        lines.insert(0, '\n');
    }

    (lines, update)
}

/// Пояснение к вызову инструмента: как `tool_summary`, но с числом скрытых строк. По нему
/// соглашаются на вызов, поэтому видно, что показано не всё.
fn input_summary(value: &Value) -> String {
    let hidden_lines = main_text(value).trim().lines().count().saturating_sub(1);
    let summary = tool_summary(value);
    match hidden_lines {
        0 => summary,
        lines => Phrase::HiddenLines {
            text: &summary.trim_end_matches('…'),
            lines,
        }
        .to_string(),
    }
}

/// Входные данные вызова целиком: каждое поле под своим именем, со всеми строками. Пусто, если
/// всё уже показал `input_summary`.
fn whole_input(input: &Value) -> String {
    let Some(fields) = input.as_object() else {
        return String::new();
    };
    let is_shown = |value: &Value| {
        value.as_str().is_some_and(|text| {
            text.lines().count() <= 1 && text.chars().count() <= MAX_TOOL_SUMMARY
        })
    };
    if fields.len() <= 1 && fields.values().all(is_shown) {
        return String::new();
    }
    let field_lines = fields.iter().map(|(name, value)| {
        let text = value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_owned);
        let lines: Vec<&str> = text.lines().collect();
        match lines[..] {
            [] => format!("    {name}:\n"),
            [line] => format!("    {name}: {line}\n"),
            _ => format!("    {name}:\n        {}\n", lines.join("\n        ")),
        }
    });

    field_lines.collect()
}

/// Короткое пояснение в одну строку: начало `main_text`.
fn tool_summary(value: &Value) -> String {
    let text = main_text(value);
    let line = text.trim().lines().next().unwrap_or_default();
    match line.char_indices().nth(MAX_TOOL_SUMMARY) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line.to_owned(),
    }
}

/// Главное поле входных данных инструмента, а если его нет - сам текст.
fn main_text(value: &Value) -> String {
    let keys = [
        "file_path",
        "notebook_path",
        "command",
        "pattern",
        "description",
        "url",
        "query",
        "prompt",
    ];
    let main_field = keys.iter().find_map(|key| value.get(key)?.as_str());
    match (main_field.or(value.as_str()), value) {
        (Some(text), _) => text.to_owned(),
        // Итог инструмента бывает списком блоков текста.
        (None, Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        (None, Value::Null) => String::new(),
        (None, other) => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_become_transcript_lines() {
        let mut is_answer_open = false;
        let mut transcript = String::new();
        let mut updates = Vec::new();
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
                "subtype": "can_use_tool", "tool_name": "Bash",
                "input": {"command": "ls\n-la", "timeout": 5},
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
            let (text, event) = read(&mut is_answer_open, event);
            transcript += &text;
            updates.extend(event);
        }

        assert_eq!(
            transcript,
            "\n> сделай\n> это\n\nПравлю файл.\n[Edit] /p/a.rs\n[нужно разрешение] Bash: ls… (ещё 1 строка)\n    \
             command:\n        ls\n        -la\n    timeout: 5\n\
             [хук PostToolUse:Edit, код 2] LINT: плохо\n[отказ] нельзя\n[ошибка] error_max_turns\n\n"
        );
        assert!(
            matches!(&updates[0], ChatUpdate::PermissionAsked(id, question, input)
            if id == "r1" && question == "Bash: ls… (ещё 1 строка)" && input["command"] == "ls\n-la")
        );
        assert!(
            matches!(&updates[1], ChatUpdate::FileEdited(path) if path == Path::new("/p/a.rs"))
        );
        assert!(matches!(updates[2], ChatUpdate::Done) && updates.len() == 3);
    }

    #[test]
    fn hidden_lines_of_a_call_are_counted() {
        let command = |text: &str| input_summary(&json!({"command": text}));
        assert_eq!(command("ls"), "ls");
        assert_eq!(command("ls\n"), "ls");
        assert_eq!(command("ls\nrm -rf ~\npwd"), "ls… (ещё 2 строки)");
        let long = "я".repeat(MAX_TOOL_SUMMARY + 5);
        assert!(command(&format!("{long}\nrm")).ends_with("я… (ещё 1 строка)"));
        assert!(command(&long).ends_with("я…"));
    }

    #[test]
    fn permission_shows_the_whole_call() {
        assert_eq!(whole_input(&json!({"command": "ls"})), "");
        assert_eq!(
            whole_input(&json!({"command": "ls\nrm"})).lines().count(),
            3
        );
        let long = "я".repeat(MAX_TOOL_SUMMARY + 5);
        assert!(whole_input(&json!({"command": long})).contains(&long));
        let edit = json!({"file_path": "/p/a", "new_string": "", "old_string": "а"});
        assert_eq!(
            whole_input(&edit),
            "    file_path: /p/a\n    new_string:\n    old_string: а\n"
        );
        assert_eq!(whole_input(&json!({"list": [1, 2]})), "    list: [1,2]\n");
    }

    #[test]
    fn session_is_read_back_from_its_line() {
        assert_eq!(session_of(&session_line("1-2")), Some("1-2"));
        assert_eq!(session_of("> привет\n"), None);
    }

    #[test]
    fn skipped_event_does_not_leave_the_chat_busy() {
        let (update, reply) =
            skipped_event(br#"{"type":"result","subtype":"success","result":"x"#, "");
        assert!(matches!(update, Some(ChatUpdate::Done)) && reply.is_none());
        let request = br#"{"type":"control_request","request_id":"r7","request":{"subtype":"can"#;
        let (update, reply) = skipped_event(request, "длинно");
        assert!(update.is_none());
        let reply: Value = serde_json::from_str(&reply.unwrap()).unwrap();
        assert_eq!(reply["response"]["request_id"], "r7");
        assert_eq!(reply["response"]["response"]["behavior"], "deny");
        assert_eq!(reply["response"]["response"]["message"], "длинно");
        let (update, reply) =
            skipped_event(br#"{"type":"assistant","message":{"type":"result""#, "");
        assert!(update.is_none() && reply.is_none());
    }

    #[test]
    fn brief_is_one_short_line() {
        assert_eq!(tool_summary(&json!({"other": 1})), "{\"other\":1}");
        let notebook = json!({"new_source": "x", "notebook_path": "/a.ipynb"});
        assert_eq!(tool_summary(&notebook), "/a.ipynb");
        let blocks = json!([{"text": "раз"}, {"text": "два"}]);
        assert_eq!(tool_summary(&blocks), "раз");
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
        let dir = crate::infra::util::TempDir::new("chathead");
        let transcript = dir.join("a.md");
        fs::write(&transcript, "# Claude: a\n\n> привет\n").unwrap();
        assert_eq!(first_line(&transcript).as_deref(), Some("привет"));
        let late_text = format!("{}\n> поздно\n", "x".repeat(MAX_FIRST_LINE_SEARCH as usize));
        fs::write(&transcript, late_text).unwrap();
        assert_eq!(first_line(&transcript), None);
    }

    #[test]
    fn recorded_session_lies_in_the_project_folder_of_claude() {
        let name = "chat::tests::recorded_session_lies_in_the_project_folder_of_claude";
        if !crate::infra::util::is_rerun("CLAUDE_CONFIG_DIR=", name) {
            return;
        }
        let file = session_file(Path::new("/var/www/мой.проект"), "id").unwrap();
        assert!(file.ends_with(".claude/projects/-var-www-----------/id.jsonl"));
    }

    #[test]
    fn sessions_follow_the_configured_folder_of_claude() {
        let name = "chat::tests::sessions_follow_the_configured_folder_of_claude";
        if !crate::infra::util::is_rerun("CLAUDE_CONFIG_DIR=/настройки", name) {
            return;
        }
        let file = session_file(Path::new("/p"), "id").unwrap();
        assert_eq!(file, Path::new("/настройки/projects/-p/id.jsonl"));
    }
}
