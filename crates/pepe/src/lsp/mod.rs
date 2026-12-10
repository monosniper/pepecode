//! Языковой сервер (LSP): дочерний процесс, с которым редактор обменивается сообщениями JSON
//! через его ввод и вывод. Сервер запускается, когда его впервые о чём-то спрашивают.

pub mod cached;
pub mod initialize;
pub(crate) mod language_servers;

use std::{
    collections::{HashMap, HashSet},
    env,
    ffi::{OsStr, OsString},
    fmt::Write as _,
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    time::Duration,
};

use lsp_types::{
    ConfigurationParams, GotoDefinitionResponse, ProgressParams, ProgressParamsValue, Uri,
    WorkDoneProgress,
    notification::{Notification, PublishDiagnostics},
    request::{Request, WorkspaceConfiguration},
};
use pepe_core::{Buffer, Cursor, Snapshot};
use serde_json::{Value, json};

use crate::text::{self, Phrase, t};
use crate::{
    infra::{
        answers::{Answers, PendingQuestion},
        process::{call, tool},
        proxy::Proxy,
    },
    lang::syntax::Language,
};

/// PHPantom и сценарий typescript-language-server в каталоге серверов редактора.
pub const PHPANTOM_BIN: &str = "phpantom/phpantom_lsp";
pub const TYPESCRIPT_SCRIPT: &str =
    "typescript/node_modules/typescript-language-server/lib/cli.mjs";
/// Сколько ждать скачивания и установки языкового сервера.
const INSTALL: Duration = Duration::from_secs(600);
/// Сообщение длиннее этого сервер прислать не может: поток чтения на нём останавливается.
const LIMIT: usize = 64 << 20;
/// Строка заголовка длиннее этого - не сообщение: поток чтения на ней останавливается.
const HEADER: u64 = 8 << 10;
static SERVERS: AtomicU64 = AtomicU64::new(1);
/// Номер следующего запроса, общий для всех серверов: номер называет вопрос однозначно.
static REQUESTS: AtomicU64 = AtomicU64::new(1);

/// Текст файла и указатель JSON на место в сообщении, куда его подставляет поток записи:
/// текст собирается в строку вне UI-потока.
pub type Text = Option<(Snapshot, &'static str)>;

/// Команда запуска языкового сервера: программа и аргументы. Пустая - у языка сервера нет.
pub type Program = Vec<OsString>;

/// Запущенный языковой сервер.
pub struct Server {
    /// `None` только во время завершения.
    process: Option<Child>,
    /// Номер запуска: с ним приходят события этого сервера.
    pub id: u64,
    /// Сообщения серверу: их пишет в его ввод отдельный поток.
    input: Sender<(Value, Text)>,
    /// Ответы на прошлые вопросы, вопросы в ожидании свежего ответа и файлы, правленные
    /// с открытия: их закрытие возвращает серверу текст с диска.
    answers: Answers<Value>,
    asking: HashMap<u64, PendingQuestion>,
    edited: HashSet<PathBuf>,
    /// Отправитель ответов из кэша: они идут тем же путём, что и ответы сервера.
    proxy: Proxy<(u64, Option<Value>)>,
}

impl Server {
    /// Запускает сервер командой `command` в каталоге проекта `root`. Его ответы приходят с
    /// номером запуска, конец работы - номером и `None`.
    pub fn start(
        command: &[OsString],
        root: &Path,
        proxy: Proxy<(u64, Option<Value>)>,
    ) -> Result<Self, String> {
        if command.is_empty() {
            return Err(t(text::Text::EmptyServerCommand).into());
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
        let id = SERVERS.fetch_add(1, Ordering::Relaxed);
        let answering = proxy.clone();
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
        let replies = input.clone();
        crate::infra::guard::spawn("вывод сервера", move || {
            let mut output = BufReader::new(output);
            while let Some(message) = read(&mut output) {
                let sent = match (message.get("id"), message.get("method")) {
                    // Запрос сервера к редактору (настройки, регистрация возможностей) ждёт
                    // ответа: редактор отвечает пустым, иначе сервер может остановиться.
                    (Some(request), Some(_)) => {
                        let result = empty_reply(&message);
                        let reply = json!({"jsonrpc": "2.0", "id": request, "result": result});

                        replies.send((reply, None)).is_ok()
                    }
                    (Some(_), None) => proxy.send_event((id, Some(message))).is_ok(),
                    // О ходе своей работы (индексация проекта) сервер сообщает уведомлениями.
                    (None, Some(method))
                        if progress(&message).is_some() || method == PublishDiagnostics::METHOD =>
                    {
                        proxy.send_event((id, Some(message))).is_ok()
                    }
                    // Остальные уведомления сервера редактору не нужны.
                    _ => true,
                };
                if !sent {
                    break;
                }
            }
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event((id, None));
        });

        Ok(Self {
            process: Some(process),
            id,
            input,
            answers: Answers::new(cached::LIMIT),
            asking: HashMap::new(),
            edited: HashSet::new(),
            proxy: answering,
        })
    }

    /// Отправляет запрос `R` и возвращает его номер: с ним придёт ответ. Известный ответ на тот
    /// же вопрос приходит раньше ответа сервера тем же событием, с полем `cached::MARK`.
    pub fn request<R: Request>(&mut self, params: R::Params) -> u64 {
        let method = R::METHOD;
        let params = serde_json::to_value(params).expect("типы протокола записываются в JSON");
        let id = REQUESTS.fetch_add(1, Ordering::Relaxed);
        if let Some(key) = cached::key(method, &params) {
            let (known, asking) = self.answers.ask(key);
            if let Some(result) = known {
                let message = json!({"id": id, "result": result, cached::MARK: true});
                // Ошибка означает, что цикл событий уже завершён.
                let _ = self.proxy.send_event((self.id, Some(message)));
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
        // Ошибка означает, что сервер завершился: конец работы придёт итогом с `None`.
        let _ = self.input.send((message, text));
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

/// Команда для показа: программа и аргументы через пробел.
pub fn shown(command: &[OsString]) -> String {
    let words: Vec<_> = command.iter().map(|word| word.to_string_lossy()).collect();

    words.join(" ")
}

/// Подготовка сервера: находит или ставит его в каталог серверов редактора и даёт команду
/// запуска. Получает домашний каталог и каталог серверов.
type Provider = fn(&Path, &Path) -> Result<Program, String>;

/// Модули языков с языковым сервером и подготовка их серверов.
const PROVIDERS: [(&str, Provider); 4] = [
    ("php", phpantom),
    ("javascript", typescript),
    ("typescript", typescript),
    ("rust", rust_analyzer),
];

/// Есть ли у модуля языка `module` языковой сервер; у остальных - только подсветка.
pub fn has_server(module: usize) -> bool {
    PROVIDERS
        .iter()
        .any(|(name, _)| *name == Language::MODULES[module])
}

/// Команда запуска языкового сервера модуля языка `module`; `None` - у языка сервера нет.
/// Сервер, которого на машине нет, ставится в каталог данных редактора: вызывать из фонового
/// потока. `custom` - команда из настроек (`process::command`).
pub fn provide(module: usize, custom: &str) -> Result<Option<Program>, String> {
    let home = crate::platform::home().ok_or(t(text::Text::NoHome))?;
    if !custom.is_empty() {
        return crate::infra::process::command(custom, &home).map(Some);
    }
    let Some((_, provider)) =
        (PROVIDERS.iter()).find(|(name, _)| *name == Language::MODULES[module])
    else {
        return Ok(None);
    };
    let data = crate::platform::data().ok_or(t(text::Text::NoHome))?;

    provider(&home, &data.join("servers")).map(Some)
}

/// PHPantom: из PATH либо готовая сборка с его страницы выпусков (архив с одним файлом).
fn phpantom(home: &Path, servers: &Path) -> Result<Program, String> {
    if let Some(found) = tool("phpantom_lsp", home) {
        return Ok(vec![found.into()]);
    }
    let place = servers.join("phpantom");
    let binary = servers.join(PHPANTOM_BIN);
    if !binary.is_file() {
        let failed = |why: String| Phrase::PhpServerNotInstalled(&why).to_string();
        fs::create_dir_all(&place).map_err(|error| failed(error.to_string()))?;
        let archive = place.join("phpantom.tar.gz");
        let fetched = fetch(&archive).and_then(|()| {
            let unpack: [&OsStr; 4] = [
                "xzf".as_ref(),
                archive.as_ref(),
                "-C".as_ref(),
                place.as_ref(),
            ];
            call("tar", &unpack, None, None, INSTALL).map(drop)
        });
        let _ = fs::remove_file(&archive);
        fetched.map_err(failed)?;
        if !binary.is_file() {
            return Err(failed(t(text::Text::NoPhpantomInArchive).into()));
        }
    }

    Ok(vec![binary.into()])
}

/// Скачивает готовую сборку PHPantom под эту систему в `archive` и сверяет её SHA-256.
fn fetch(archive: &Path) -> Result<(), String> {
    let (url, sum) = crate::platform::PHPANTOM.ok_or(t(text::Text::NoBuildForSystem))?;
    let download: [&OsStr; 5] = [
        "-sfL".as_ref(),
        "-m".as_ref(),
        "300".as_ref(),
        "-o".as_ref(),
        archive.as_ref(),
    ];
    let download = download.into_iter().chain([url.as_ref()]);
    call("curl", &download.collect::<Vec<_>>(), None, None, INSTALL)?;
    match crate::platform::sha256(archive, INSTALL)? == sum {
        true => Ok(()),
        false => Err(t(text::Text::ChecksumMismatch).into()),
    }
}

/// typescript-language-server: ставится через npm в каталог серверов, запускается node.
fn typescript(home: &Path, servers: &Path) -> Result<Program, String> {
    let prefix = servers.join("typescript");
    let script = servers.join(TYPESCRIPT_SCRIPT);
    let node = tool("node", home).ok_or(t(text::Text::NeedNode))?;
    // Модули javascript и typescript ставят один сервер в один каталог: установки идут по
    // одной, вторая находит готовый. Подготовку серверов других языков замок не держит.
    static INSTALLING: Mutex<()> = Mutex::new(());
    let _installing = INSTALLING.lock().unwrap_or_else(PoisonError::into_inner);
    if !script.exists() {
        let npm = tool("npm", home).ok_or(t(text::Text::NeedNpm))?;
        // npm запускает node по имени: каталог найденного node встаёт в начало PATH.
        let bin = node.parent().unwrap_or(Path::new("/"));
        let path = env::join_paths(
            [bin.to_owned()]
                .into_iter()
                .chain(env::split_paths(&env::var_os("PATH").unwrap_or_default())),
        );
        let mut variable = OsString::from("PATH=");
        variable.push(path.map_err(|error| error.to_string())?);
        let install: [&OsStr; 7] = [
            variable.as_ref(),
            npm.as_ref(),
            "install".as_ref(),
            "--no-audit".as_ref(),
            "--no-fund".as_ref(),
            "--prefix".as_ref(),
            prefix.as_ref(),
        ];
        let packages = ["typescript-language-server", "typescript"].map(OsStr::new);
        let install: Vec<&OsStr> = install.into_iter().chain(packages).collect();
        call("env", &install, None, None, INSTALL).map_err(|output| {
            let last = output
                .trim()
                .lines()
                .last()
                .unwrap_or(t(text::Text::NoExplanation));

            Phrase::ServerNotInstalled(&last).to_string()
        })?;
        if !script.exists() {
            return Err(t(text::Text::NpmNoScript).into());
        }
    }

    Ok(vec![node.into(), script.into(), "--stdio".into()])
}

/// rust-analyzer: компонент rustup, ставится им же.
fn rust_analyzer(home: &Path, _: &Path) -> Result<Program, String> {
    let rustup = tool("rustup", home).ok_or(t(text::Text::NeedRustup))?;
    let run = |arguments: &[&str]| call(&rustup, arguments, None, None, INSTALL);
    let listed = run(&["component", "list", "--installed"])?;
    if !listed.contains("rust-analyzer") {
        run(&["component", "add", "rust-analyzer"])
            .map_err(|why| Phrase::RustAnalyzerNotInstalled(&why).to_string())?;
    }

    Ok(vec![rustup.with_file_name("rust-analyzer").into()])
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

/// Вид уведомления `message` о ходе работы и доля сделанного в процентах, если сервер её
/// назвал: `$/progress` протокола и свои уведомления индексации PHPantom; `None` - уведомление
/// не о работе.
pub fn progress(message: &Value) -> Option<(Progress, Option<u64>)> {
    match message.get("method")?.as_str()? {
        "indexingStarted" => Some((Progress::Begin, None)),
        "indexingEnded" => Some((Progress::End, None)),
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
/// сделанного считается по каждой отдельно. Свои уведомления PHPantom - одна общая работа.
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
    fn custom_command_is_split_and_servers_come_from_one_table() {
        let php = Language::Php.module();
        let custom = provide(php, "/bin/sh  /a b/x.js --stdio").unwrap().unwrap();
        assert_eq!(
            custom,
            ["/bin/sh", "/a", "b/x.js", "--stdio"].map(OsString::from)
        );
        assert!(has_server(php) && has_server(Language::Tsx.module()));
        assert!(!has_server(Language::Json.module()));
        assert_eq!(provide(Language::Json.module(), ""), Ok(None));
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
        assert_eq!(
            progress(&json!({"method": "indexingEnded"})),
            Some((Progress::End, None))
        );
    }
}
