//! Языковой сервер (LSP): дочерний процесс, с которым редактор обменивается сообщениями JSON
//! через его ввод и вывод. Сервер запускается, когда его впервые о чём-то спрашивают.

pub mod cached;
pub mod initialize;
pub(crate) mod language_servers;
pub(crate) mod msg;
pub mod registry;

use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    fmt::Write as _,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::mpsc::{self, Sender},
};

use lsp_types::{
    ConfigurationParams, GotoDefinitionResponse, ProgressParams, ProgressParamsValue, Uri,
    WorkDoneProgress,
    notification::{Notification, PublishDiagnostics},
    request::{Request, WorkspaceConfiguration},
};
use pepe_core::{Buffer, Cursor, Snapshot};
use serde_json::{Value, json};

use crate::app::Reply;
use crate::infra::answers::{Answers, PendingQuestion};
use crate::lsp::{language_servers::Servers, msg::ServersMsg};
use crate::text::{self, Phrase, t};

/// Сообщение длиннее этого сервер прислать не может: поток чтения на нём останавливается.
const LIMIT: usize = 64 << 20;
/// Строка заголовка длиннее этого - не сообщение: поток чтения на ней останавливается.
const HEADER: u64 = 8 << 10;

/// Текст файла и указатель JSON на место в сообщении, куда его подставляет поток записи:
/// текст собирается в строку вне UI-потока.
pub type Text = Option<(Snapshot, &'static str)>;

/// Команда запуска языкового сервера: программа и аргументы. Пустая - у языка сервера нет.
pub type Program = Vec<OsString>;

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

/// Команда для показа: программа и аргументы через пробел.
pub fn shown(command: &[OsString]) -> String {
    let words: Vec<_> = command.iter().map(|word| word.to_string_lossy()).collect();

    words.join(" ")
}

/// Ответ `result` на запрос `R`; `None` - ответ не по протоколу, он уходит в журнал.
pub fn parse<R: Request>(result: Value) -> Option<R::Result> {
    serde_json::from_value(result)
        .inspect_err(|error| log!("ответ на {} не по протоколу: {error}", R::METHOD))
        .ok()
}

/// Пишет сообщение с заголовком длины.
fn write(output: &mut impl Write, message: &Value) -> std::io::Result<()> {
    let body = message.to_string();
    write!(output, "Content-Length: {}\r\n\r\n{body}", body.len())?;

    output.flush()
}

/// Читает одно сообщение: заголовки до пустой строки, затем тело указанной длины.
/// `None` - вывод закрыт или в нём не сообщение.
fn read(input: &mut impl BufRead) -> Option<Value> {
    let mut length = None;
    loop {
        let mut header = String::new();
        let read = input.take(HEADER).read_line(&mut header).ok()?;
        if read == 0 || !header.ends_with('\n') {
            return None;
        }
        let header = header.trim();
        if header.is_empty() {
            break;
        }
        if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let mut body = vec![0; length.filter(|&length| length <= LIMIT)?];
    input.read_exact(&mut body).ok()?;

    serde_json::from_slice(&body).ok()
}

/// Адрес файла для сервера: `file://` и путь, где всё, кроме букв, цифр и `-._~/`, записано
/// как `%XX`.
pub fn uri(path: &Path) -> Uri {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_encoded_bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            uri.push(byte as char);
        } else {
            // Запись в строку не отказывает.
            let _ = write!(uri, "%{byte:02X}");
        }
    }

    uri.parse()
        .expect("адрес из разрешённых знаков и %XX - верный URI")
}

/// Путь файла из адреса `file://`.
pub fn path(uri: &str) -> Option<PathBuf> {
    let local = uri.strip_prefix("file://")?;
    let encoded = local.strip_prefix("localhost").unwrap_or(local).as_bytes();
    let (mut bytes, mut at) = (Vec::with_capacity(encoded.len()), 0);
    while let Some(&byte) = encoded.get(at) {
        let hex = encoded
            .get(at + 1..at + 3)
            .and_then(|hex| std::str::from_utf8(hex).ok());
        match hex
            .filter(|_| byte == b'%')
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            Some(decoded) => {
                bytes.push(decoded);
                at += 3;
            }
            None => {
                bytes.push(byte);
                at += 1;
            }
        }
    }

    Some(crate::platform::os_string(bytes).into())
}

/// Пустой ответ на запрос сервера `request`: на `workspace/configuration` - по `null` на
/// каждый запрошенный раздел, как требует протокол, на остальные - `null`.
fn empty_reply(request: &Value) -> Value {
    if request.get("method").and_then(Value::as_str) != Some(WorkspaceConfiguration::METHOD) {
        return Value::Null;
    }
    let params = request.get("params").cloned().unwrap_or_default();
    let items = serde_json::from_value::<ConfigurationParams>(params)
        .map_or(0, |params| params.items.len());

    Value::Array(vec![Value::Null; items])
}

/// Номер символа в строке `line` по позиции `units` в единицах UTF-16, которыми считает
/// сервер. Позиция за концом строки остаётся за концом на столько же.
pub fn column(line: &str, units: usize) -> usize {
    let mut seen = 0;
    for (index, char) in line.chars().enumerate() {
        if seen >= units {
            return index;
        }
        seen += char.len_utf16();
    }

    line.chars().count() + units.saturating_sub(seen)
}

/// Место протокола как есть: позиция в строке - в единицах сервера.
pub fn point(position: lsp_types::Position) -> Cursor {
    Cursor {
        line: position.line as usize,
        column: position.character as usize,
    }
}

/// Место `line`, `units` (в единицах UTF-16) в тексте `buffer` - в символах.
pub fn cursor(buffer: &Buffer, line: usize, units: usize) -> Cursor {
    let column = match line < buffer.line_count() {
        true => column(&buffer.line(line, 0..buffer.line_len(line)), units),
        false => units,
    };

    Cursor { line, column }
}

/// Места из ответа сервера на вопрос об определении, реализации или использованиях: файл,
/// строка и позиция в строке в единицах UTF-16. Ответ - одно место, список мест или список
/// связей с местом в `targetUri`.
pub fn locations(result: Option<GotoDefinitionResponse>) -> Vec<(PathBuf, usize, usize)> {
    let place = |uri: &Uri, range: &lsp_types::Range| {
        let start = range.start;

        Some((
            path(uri.as_str())?,
            start.line as usize,
            start.character as usize,
        ))
    };
    match result {
        None => Vec::new(),
        Some(GotoDefinitionResponse::Scalar(one)) => {
            place(&one.uri, &one.range).into_iter().collect()
        }
        Some(GotoDefinitionResponse::Array(list)) => (list.iter())
            .filter_map(|it| place(&it.uri, &it.range))
            .collect(),
        Some(GotoDefinitionResponse::Link(links)) => (links.iter())
            .filter_map(|it| place(&it.target_uri, &it.target_selection_range))
            .collect(),
    }
}

/// Уведомление сервера о ходе работы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Progress {
    Begin,
    Report,
    End,
}

/// Вид уведомления `message` о ходе работы (`$/progress` протокола) и доля сделанного в
/// процентах, если сервер её назвал; `None` - уведомление не о работе.
pub fn progress(message: &Value) -> Option<(Progress, Option<u64>)> {
    match message.get("method")?.as_str()? {
        lsp_types::notification::Progress::METHOD => {
            let params = message.get("params")?.clone();
            let ProgressParamsValue::WorkDone(work) =
                serde_json::from_value::<ProgressParams>(params).ok()?.value;
            let (kind, done) = match work {
                WorkDoneProgress::Begin(begin) => (Progress::Begin, begin.percentage),
                WorkDoneProgress::Report(report) => (Progress::Report, report.percentage),
                WorkDoneProgress::End(_) => (Progress::End, None),
            };

            Some((kind, done.map(u64::from)))
        }
        _ => None,
    }
}

/// Метка работы уведомления `$/progress` `message`: у каждой работы сервера своя, доля
/// сделанного считается по каждой отдельно.
pub fn progress_token(message: &Value) -> String {
    match message.pointer("/params/token") {
        Some(Value::String(token)) => token.clone(),
        Some(token) => token.to_string(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_request_gets_a_null_per_item() {
        let params = json!({"items": [{"section": "a"}, {"scopeUri": "file:///p"}]});
        let request = |method: &str| json!({"id": 1, "method": method, "params": params});
        assert_eq!(
            empty_reply(&request("workspace/configuration")),
            json!([null, null])
        );
        assert_eq!(
            empty_reply(&request("client/registerCapability")),
            Value::Null
        );
    }

    #[test]
    fn utf16_position_becomes_a_character_number() {
        assert_eq!(column("😀a", 2), 1);
        assert_eq!(column("😀a", 3), 2);
        assert_eq!(column("абв", 2), 2);
        assert_eq!(column("ab", 5), 5);
    }

    #[test]
    fn message_is_framed_by_its_length() {
        let mut wire = Vec::new();
        write(&mut wire, &json!({"id": 1, "текст": "да"})).unwrap();
        let text = String::from_utf8(wire.clone()).unwrap();
        assert!(text.starts_with("Content-Length: 28\r\n\r\n{"));

        // Два сообщения подряд, у второго лишний заголовок и другой регистр.
        wire.extend(b"content-length: 2\r\nContent-Type: x\r\n\r\n{}");
        let mut input = BufReader::new(wire.as_slice());
        assert_eq!(read(&mut input), Some(json!({"id": 1, "текст": "да"})));
        assert_eq!(read(&mut input), Some(json!({})));
        assert_eq!(read(&mut input), None);
        let huge = format!("Content-Length: {}\r\n\r\n{{}}", usize::MAX);
        assert_eq!(read(&mut BufReader::new(huge.as_bytes())), None);
        // Вывод без перевода строки читается не дальше предела заголовка.
        let mut noise = std::io::Cursor::new(vec![b'x'; 1 << 20]);
        assert_eq!(read(&mut noise), None);
        assert_eq!(noise.position(), HEADER);
        assert_eq!(
            read(&mut BufReader::new(&b"Content-Length: 9\r\n\r\n{}"[..])),
            None
        );
    }

    #[test]
    fn file_address_round_trips_through_percent_encoding() {
        let file = Path::new("/home/u/мой проект/a+b.rs");
        let address = uri(file);

        assert_eq!(
            address.as_str(),
            "file:///home/u/%D0%BC%D0%BE%D0%B9%20%D0%BF%D1%80%D0%BE%D0%B5%D0%BA%D1%82/a%2Bb.rs"
        );
        assert_eq!(path(address.as_str()).as_deref(), Some(file));
        assert_eq!(path("file:///a%2").as_deref(), Some(Path::new("/a%2")));
        assert_eq!(path("file://localhost/a").as_deref(), Some(Path::new("/a")));
        assert_eq!(
            path("file:///%FF").unwrap().as_os_str().as_encoded_bytes(),
            b"/\xFF"
        );
        assert_eq!(path("https://x/y"), None);
    }

    /// Образцы ответа на `textDocument/definition` из спецификации: `Location`, `Location[]`,
    /// `LocationLink[]` и `null`.
    #[test]
    fn definition_answer_is_read_in_all_its_shapes() {
        let start =
            json!({"start": {"line": 4, "character": 7}, "end": {"line": 4, "character": 9}});
        let whole =
            json!({"start": {"line": 3, "character": 0}, "end": {"line": 9, "character": 1}});
        let one = json!({"uri": "file:///p/a.rs", "range": start});
        let link = json!({"originSelectionRange": start, "targetUri": "file:///p/b.rs",
            "targetRange": whole, "targetSelectionRange": start});
        let place = |name: &str| (PathBuf::from(name), 4, 7);
        let read = |result: Value| {
            locations(parse::<lsp_types::request::GotoDefinition>(result).flatten())
        };

        assert_eq!(read(one.clone()), [place("/p/a.rs")]);
        assert_eq!(
            read(json!([one, one])),
            [place("/p/a.rs"), place("/p/a.rs")]
        );
        assert_eq!(read(json!([link])), [place("/p/b.rs")]);
        assert_eq!(read(Value::Null), []);
        assert_eq!(read(json!([])), []);
        assert_eq!(read(json!([{"uri": "http://x", "range": start}])), []);
        assert_eq!(read(json!([5])), [], "не по протоколу");
    }

    #[test]
    fn work_progress_is_read_with_its_percentage() {
        let work = |value: Value| json!({"method": "$/progress", "params": {"token": "t", "value": value}});
        assert_eq!(
            progress(&work(
                json!({"kind": "begin", "title": "Индексация", "percentage": 5})
            )),
            Some((Progress::Begin, Some(5)))
        );
        assert_eq!(
            progress(&work(json!({"kind": "report", "message": "1/3"}))),
            Some((Progress::Report, None))
        );
        assert_eq!(
            progress(&work(json!({"kind": "end"}))),
            Some((Progress::End, None))
        );
        assert_eq!(progress(&work(json!({"kind": "other"}))), None);
    }
}
