//! Чат с Claude Code: дочерний процесс `claude` в потоковом режиме. Его события становятся
//! текстом стенограммы: он дописывается в файл и уходит окну, которое показывает этот файл
//! во вкладке.

use crate::app::ClaudeEvent;
pub(crate) mod chats;

use std::{
    ffi::OsString,
    fs::{self, OpenOptions},
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        OnceLock,
        mpsc::{self, Sender},
    },
};

use serde_json::{Value, json};

use crate::infra::proxy::Proxy;
use crate::text::{Phrase, Text, t};

/// Начало первой строки стенограммы: за ним каталог, в котором работает чат.
pub const TITLE: &str = "# Claude: ";
/// Наибольшая длина пояснения к вызову инструмента, в символах.
const BRIEF: usize = 160;

/// Предел строки вывода claude (одного события JSON), байт: длиннее - пропускается с пометкой
/// в стенограмме.
const LINE: u64 = 64 << 20;

/// Что произошло в чате.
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

/// Запущенный чат.
pub struct Chat {
    /// `None` только во время завершения.
    process: Option<Child>,
    /// Строки для ввода процесса: их пишет отдельный поток.
    input: Sender<String>,
}

/// Готовый запуск чата: команда из настроек, её слова с полным путём программы и продолжается
/// ли записанная сессия.
pub struct Launch {
    command: String,
    words: Vec<OsString>,
    resume: bool,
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

impl Chat {
    /// Запускает готовый `launch` в каталоге `root`. Сессия `session` продолжается, если
    /// Claude Code её уже записал, иначе начинается. События чата приходят с путём стенограммы
    /// `script`.
    pub fn start(
        launch: Launch,
        root: &Path,
        script: PathBuf,
        session: &str,
        proxy: Proxy<(PathBuf, ChatUpdate)>,
    ) -> Result<Self, String> {
        let Launch {
            command,
            words,
            resume,
        } = launch;
        let mut words = words.into_iter();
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
            .args([if resume { "--resume" } else { "--session-id" }, session])
            .current_dir(root)
            // С ключом API чат шёл бы мимо подписки.
            .env_remove("ANTHROPIC_API_KEY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                Phrase::NotStarted {
                    program: &command,
                    error: &error,
                }
                .to_string()
            })?;
        let pipes = (
            process.stdin.take(),
            process.stdout.take(),
            process.stderr.take(),
        );
        let (Some(mut pipe), Some(output), Some(mut errors)) = pipes else {
            crate::infra::process::end(process);

            return Err(t(Text::ClaudeNoPipes).into());
        };
        let (input, lines) = mpsc::channel::<String>();
        crate::infra::guard::spawn("ввод чата", move || {
            // Запись прекращается, когда чат закрыт или процесс перестал читать.
            let sent = |line: String| writeln!(pipe, "{line}").and_then(|()| pipe.flush()).is_ok();
            lines.into_iter().all(sent);
        });
        // Дописывает текст в файл стенограммы (окно создаёт и читает его до запуска чата) и отдаёт
        // окну.
        let scribe = move || {
            let (script, proxy) = (script.clone(), proxy.clone());

            // Файл открывается при первой удачной попытке и держится до конца потока.
            let mut file: Option<fs::File> = None;
            move |told: ChatUpdate| {
                if let ChatUpdate::Appended(text) = &told {
                    if file.is_none() {
                        file = OpenOptions::new().append(true).open(&script).ok();
                    }
                    // Стенограмма на диске - копия для следующих запусков: вкладка получит текст и
                    // так.
                    if let Some(file) = &mut file {
                        let _ = file.write_all(text.as_bytes());
                    }
                }

                proxy.send_event((script.clone(), told)).is_ok()
            }
        };
        let mut complain = scribe();
        crate::infra::guard::spawn("ошибки чата", move || {
            // То, чем claude объясняет отказ запуска: без этого чат завершался бы молча. Сверх
            // 64 КБ вывод дочитывается в никуда: закрытый канал уронил бы claude на записи.
            let mut said = Vec::new();
            let _ = (&mut errors).take(64 << 10).read_to_end(&mut said);
            let _ = std::io::copy(&mut errors, &mut std::io::sink());
            let said = String::from_utf8_lossy(&said);
            if !said.trim().is_empty() {
                complain(ChatUpdate::Appended(format!("[claude] {}\n", said.trim())));
            }
        });
        let mut tell = scribe();
        crate::infra::guard::spawn("вывод чата", move || {
            let mut open = false;
            for (line, cut) in crate::infra::util::lines(BufReader::new(output), LINE) {
                if cut {
                    let skipped = Phrase::LineSkipped(LINE >> 20);
                    if !tell(ChatUpdate::Appended(format!("[pepe] {skipped}\n"))) {
                        return;
                    }
                    continue;
                }
                let Ok(event) = serde_json::from_slice::<Value>(&line) else {
                    continue;
                };
                let (text, told) = read(&mut open, &event);
                if (!text.is_empty() && !tell(ChatUpdate::Appended(text)))
                    || told.is_some_and(|told| !tell(told))
                {
                    return;
                }
            }
            tell(ChatUpdate::Ended);
        });

        Ok(Self {
            process: Some(process),
            input,
        })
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
        self.process
            .take()
            .into_iter()
            .for_each(crate::infra::process::end);
    }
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
    crate::platform::uuid()
}

/// Каталог стенограмм: `$XDG_STATE_HOME/pepe/chats`; считается один раз.
pub fn home() -> Option<&'static Path> {
    static HOME: OnceLock<Option<PathBuf>> = OnceLock::new();

    HOME.get_or_init(|| Some(crate::platform::state()?.join("chats")))
        .as_deref()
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

impl crate::app::App {
    /// Событие чатов Claude: сохранённые чаты, событие чата, запуск.
    pub(crate) fn on_claude(&mut self, event: ClaudeEvent) {
        match event {
            ClaudeEvent::Chats(chats) => self.listed(chats),
            ClaudeEvent::Chat(script, told) => self.on_chat_update(&script, told),
            ClaudeEvent::Launched(script, launch) => self.launched(script, launch),
        }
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
