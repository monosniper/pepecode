//! Записи отладки об обмене с сервером языка: `lsp >` - сообщения ему, `lsp <` - от него.

use std::{
    collections::HashMap,
    ffi::OsString,
    io,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
    time::Instant,
};

use lsp_types::notification::{
    DidChangeTextDocument, DidChangeWatchedFiles, DidOpenTextDocument, DidSaveTextDocument,
    Notification, Progress,
};
use serde_json::Value;

use super::{path, server_name};
use crate::infra::{
    log::{MAX_LOG_LINE, is_debug},
    secrets::without_secrets,
};

/// Сколько байт тела пишется у обычного сообщения.
const MAX_BODY: usize = 2 << 10;

/// Запас, с которым берётся тело до вырезания секретов: иначе от секрета на краю осталась бы часть,
/// по которой его не узнать.
const SECRET_MARGIN: usize = 4 << 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    ToServer,
    FromServer,
}

/// Вопрос, на который ещё не ответили.
struct Question {
    method: String,
    asked_at: Instant,
    /// Он о файле, содержимое которого в журнал не пишется.
    is_about_secrets: bool,
}

/// Обмен с одним процессом сервера.
pub struct TrafficLog {
    server: String,
    /// Вопросы по тому, кто спросил, и номеру: у сторон номера свои.
    questions: Mutex<HashMap<(Direction, String), Question>>,
}

/// Собирает не больше `limit` байт, а дальше отказывает: большое сообщение не пишется целиком ради
/// его начала.
struct LimitedText {
    bytes: Vec<u8>,
    limit: usize,
}

impl io::Write for LimitedText {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let size = bytes.len().min(self.limit - self.bytes.len());
        self.bytes.extend_from_slice(&bytes[..size]);

        Ok(size)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Считает байты.
struct Size(usize);

impl io::Write for Size {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 += bytes.len();

        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Длина сообщения в JSON.
fn size_of(message: &Value) -> usize {
    let mut size = Size(0);
    // Счётчик не отказывает.
    let _ = serde_json::to_writer(&mut size, message);

    size.0
}

/// Начало `value` в JSON без секретов, не больше `limit` байт.
fn start_of(value: &Value, limit: usize) -> String {
    let mut text = LimitedText {
        bytes: Vec::new(),
        limit: limit + SECRET_MARGIN,
    };
    // Отказ значит, что начало уже набрано.
    let _ = serde_json::to_writer(&mut text, value);
    let mut text = without_secrets(&String::from_utf8_lossy(&text.bytes));
    if text.len() > limit {
        text.truncate(text.floor_char_boundary(limit));
        text.push('…');
    }

    text
}

/// Адрес файла, о котором сообщение.
fn file_uri(message: &Value) -> Option<&str> {
    ["/params/textDocument/uri", "/params/uri"]
        .iter()
        .find_map(|place| message.pointer(place)?.as_str())
}

/// Файл ли это с переменными окружения: `.env`, `.env.local`, `prod.env`.
fn is_env_file(file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy();

    name == ".env" || name.starts_with(".env.") || name.ends_with(".env")
}

/// Изменения из `workspace/didChangeWatchedFiles`: путь и вид цифрой протокола.
fn watched_files(message: &Value) -> Vec<(String, u64)> {
    let changes = message.pointer("/params/changes").and_then(Value::as_array);
    let file = |change: &Value| {
        let uri = change.get("uri")?.as_str()?;
        let shown_path = path(uri).map_or_else(|| uri.to_owned(), |it| it.display().to_string());

        Some((shown_path, change.get("type")?.as_u64()?))
    };

    changes.into_iter().flatten().filter_map(file).collect()
}

impl TrafficLog {
    /// Записи об обмене с сервером, который запущен командой `command`; `None` - режим отладки
    /// выключен.
    pub fn start(command: &[OsString]) -> Option<Arc<Self>> {
        is_debug().then(|| {
            Arc::new(TrafficLog {
                server: server_name(command).unwrap_or_default(),
                questions: Mutex::default(),
            })
        })
    }

    /// Пишет о сообщении серверу; зовётся перед отправкой.
    pub fn sent(&self, message: &Value) {
        self.note(Direction::ToServer, message, size_of(message));
        if message.get("method").and_then(Value::as_str) == Some(DidChangeWatchedFiles::METHOD) {
            let files = watched_files(message);
            let names = |kind| {
                let names = files.iter().filter(|(_, it)| *it == kind);
                let names: Vec<&str> = names.map(|(name, _)| name.as_str()).collect();

                names.join(", ")
            };
            debug_log!(
                "watch",
                "отправлено {}: созданы [{}], изменены [{}], удалены [{}]",
                self.server,
                names(1),
                names(2),
                names(3)
            );
        }
    }

    /// Пишет о сообщении сервера длиной `size` байт.
    pub fn received(&self, message: &Value, size: usize) {
        self.note(Direction::FromServer, message, size);
    }

    /// Сервер закрыл вывод: больше от него ничего не придёт.
    pub fn ended(&self) {
        debug_log!("lsp <", "{} вывод закрыт", self.server);
    }

    fn note(&self, direction: Direction, message: &Value, size: usize) {
        let (part, asker) = match direction {
            Direction::ToServer => ("lsp >", Direction::FromServer),
            Direction::FromServer => ("lsp <", Direction::ToServer),
        };
        let server = &self.server;
        let method = message.get("method").and_then(Value::as_str);
        let id = message.get("id").map(Value::to_string);
        let is_about_secrets =
            (file_uri(message).and_then(path)).is_some_and(|it| is_env_file(&it));
        let mut questions = (self.questions.lock()).unwrap_or_else(PoisonError::into_inner);
        match (method, id) {
            (Some(method), Some(id)) => {
                let question = Question {
                    method: method.to_owned(),
                    asked_at: Instant::now(),
                    is_about_secrets,
                };
                questions.insert((direction, id.clone()), question);
                drop(questions);
                let body = body(method, message, is_about_secrets);
                debug_log!(part, "{server} {method} id {id}, {size} B: {body}");
            }
            (Some(method), None) => {
                drop(questions);
                let body = body(method, message, is_about_secrets);
                debug_log!(part, "{server} {method}, {size} B: {body}");
            }
            (None, Some(id)) => {
                let question = questions.remove(&(asker, id.clone()));
                drop(questions);
                let Some(question) = question else {
                    let body = body("", message, false);
                    debug_log!(part, "{server} ответ id {id}, {size} B: {body}");
                    return;
                };
                let time = question.asked_at.elapsed().as_millis();
                let method = &question.method;
                let body = body(method, message, question.is_about_secrets);
                debug_log!(
                    part,
                    "{server} ответ {method} id {id}, {size} B, {time} мс: {body}"
                );
            }
            (None, None) => debug_log!(part, "{server} без метода и id, {size} B"),
        }
    }
}

/// Что из сообщения `message` пишется в журнал: параметры, итог или ошибка. У уведомлений с текстом
/// файла - только путь и версия.
fn body(method: &str, message: &Value, is_about_secrets: bool) -> String {
    if [
        DidOpenTextDocument::METHOD,
        DidChangeTextDocument::METHOD,
        DidSaveTextDocument::METHOD,
    ]
    .contains(&method)
    {
        let file = file_uri(message).and_then(path).unwrap_or_default();
        let version = message.pointer("/params/textDocument/version");
        let version = version.map(|version| format!(" v{version}"));

        return format!("{}{}", file.display(), version.unwrap_or_default());
    }
    if is_about_secrets {
        return ".env ***".into();
    }
    let error = message.get("error");
    let is_whole = error.is_some()
        || method == Progress::METHOD
        || method.starts_with("window/")
        || message.pointer("/params/error").is_some();
    let content = error
        .or_else(|| message.get("params"))
        .or_else(|| message.get("result"));
    let limit = if is_whole { MAX_LOG_LINE } else { MAX_BODY };

    content.map_or_else(String::new, |content| start_of(content, limit))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn text_of_a_file_is_not_written() {
        let file = json!({"uri": "file:///p/.env", "version": 3, "text": "KEY=тайна"});
        for (method, params) in [
            ("textDocument/didOpen", json!({"textDocument": file})),
            (
                "textDocument/didChange",
                json!({"textDocument": file, "contentChanges": [{"text": "KEY=тайна"}]}),
            ),
            (
                "textDocument/didSave",
                json!({"textDocument": file, "text": "KEY=тайна"}),
            ),
        ] {
            let message = json!({"method": method, "params": params});
            assert_eq!(body(method, &message, true), "/p/.env v3");
        }
        let hint = json!({"id": 1, "result": {"contents": "KEY=тайна"}});
        assert!(!body("textDocument/hover", &hint, true).contains("тайна"));
    }

    #[test]
    fn body_is_whole_only_where_it_explains_the_work() {
        let long_text = "я".repeat(MAX_BODY);
        let body_of = |method: &str, content: Value| body(method, &content, false);
        for (method, content) in [
            ("$/progress", json!({"params": {"token": long_text}})),
            (
                "window/logMessage",
                json!({"params": {"message": long_text}}),
            ),
            (
                "textDocument/hover",
                json!({"error": {"message": long_text}}),
            ),
        ] {
            assert!(body_of(method, content).contains(&long_text), "{method}");
        }
        let start = body_of("textDocument/hover", json!({"result": long_text}));
        assert!(start.len() <= MAX_BODY + '…'.len_utf8() && start.ends_with('…'));
    }

    /// Секрет стоит на самом краю начала: от него не остаётся и части.
    #[test]
    fn secret_at_the_cut_is_masked() {
        for shift in 0..40 {
            let text = format!("{} https://имя:тайна@узел/п", "x".repeat(MAX_BODY - shift));
            let start = start_of(&json!(text), MAX_BODY);
            assert!(!start.contains("имя"), "{shift}");
        }
    }

    #[test]
    fn env_files_are_known_by_name() {
        for name in [".env", ".env.local", "prod.env"] {
            assert!(is_env_file(&Path::new("/p").join(name)), "{name}");
        }
        for name in ["env", ".envrc.py", "a.rs"] {
            assert!(!is_env_file(&Path::new("/p").join(name)), "{name}");
        }
    }
}
