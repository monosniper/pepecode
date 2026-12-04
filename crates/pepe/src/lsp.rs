//! Языковой сервер (LSP): дочерний процесс, с которым редактор обменивается сообщениями JSON
//! через его ввод и вывод. Сервер запускается, когда его впервые о чём-то спрашивают.

use std::{
    env,
    ffi::{OsStr, OsString},
    fmt::Write as _,
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::{ffi::OsStringExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::Duration,
};

use pepe_core::{Buffer, Cursor, Snapshot};
use serde_json::{Value, json};

use crate::{
    app::{Event, Proxy},
    process::call,
    syntax::Language,
};

/// Готовая сборка языкового сервера PHP (PHPantom): версия закреплена, чтобы установка
/// давала один и тот же сервер, а архив сверяется с его SHA-256.
const PHPANTOM: &str = "https://github.com/PHPantom-dev/phpantom_lsp/releases/download/1.1.0/phpantom_lsp-x86_64-unknown-linux-gnu.tar.gz";
const PHPANTOM_SHA256: &str = "f374e72ebd51d5e991bb0e7e395ec3a49b3dc75f101e69e4743f908515e9d7e7";
/// Сколько ждать скачивания и установки языкового сервера.
const INSTALL: Duration = Duration::from_secs(600);
/// Уведомление сервера об ошибках в файле.
pub const DIAGNOSTICS: &str = "textDocument/publishDiagnostics";
/// Сообщение длиннее этого сервер прислать не может: поток чтения на нём останавливается.
const LIMIT: usize = 64 << 20;
static SERVERS: AtomicU64 = AtomicU64::new(1);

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
    /// Номер следующего запроса.
    next: u64,
}

impl Server {
    /// Запускает сервер командой `command` в каталоге проекта `root`. Его ответы приходят
    /// событием `Served`, конец работы - событием `Stopped`.
    pub fn start(command: &[OsString], root: &Path, proxy: Proxy) -> Result<Self, String> {
        if command.is_empty() {
            return Err("команда сервера пуста".into());
        }
        // Пониженный приоритет: полная индексация большого проекта идёт минутами на нескольких
        // ядрах и не должна отнимать процессор у окна и остальной системы.
        let mut process = Command::new("nice")
            .args(["-n", "10"])
            .args(command)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Журнал сервера не нужен ни терминалу редактора, ни его каналам.
            .stderr(Stdio::null())
            // Своя группа процессов: с сервером завершается и то, что он запустил.
            .process_group(0)
            .spawn()
            .map_err(|error| format!("не удалось запустить \"{}\": {error}", shown(command)))?;
        let (pipe, output) = (process.stdin.take(), process.stdout.take());
        let (Some(mut pipe), Some(output)) = (pipe, output) else {
            crate::process::end(process);
            return Err("у сервера нет каналов ввода и вывода".into());
        };
        let id = SERVERS.fetch_add(1, Ordering::Relaxed);
        let (input, letters) = mpsc::channel::<(Value, Text)>();
        thread::spawn(move || {
            for (mut message, text) in letters {
                if let Some((snapshot, place)) = text {
                    let mut bytes = Vec::new();
                    // Запись в память не отказывает.
                    let _ = snapshot.write_to(&mut bytes);
                    if let Some(slot) = message.pointer_mut(place) {
                        // Снимок текста - всегда UTF-8: строка забирает байты без копии.
                        let text = String::from_utf8(bytes).unwrap_or_else(|error| {
                            String::from_utf8_lossy(error.as_bytes()).into_owned()
                        });
                        *slot = text.into();
                    }
                }
                if write(&mut pipe, &message).is_err() {
                    return;
                }
            }
        });
        let replies = input.clone();
        thread::spawn(move || {
            let mut output = BufReader::new(output);
            while let Some(message) = read(&mut output) {
                let sent = match (message.get("id"), message.get("method")) {
                    // Запрос сервера к редактору (настройки, регистрация возможностей) ждёт
                    // ответа: редактор отвечает пустым, иначе сервер может остановиться.
                    (Some(request), Some(method)) => {
                        let result = empty_reply(method.as_str(), &message["params"]);
                        let reply = json!({"jsonrpc": "2.0", "id": request, "result": result});

                        replies.send((reply, None)).is_ok()
                    }
                    (Some(_), None) => proxy.send_event(Event::Served(id, message)).is_ok(),
                    // О ходе своей работы (индексация проекта) сервер сообщает уведомлениями.
                    (None, Some(method))
                        if progress(&message).is_some() || method == DIAGNOSTICS =>
                    {
                        proxy.send_event(Event::Served(id, message)).is_ok()
                    }
                    // Остальные уведомления сервера редактору не нужны.
                    _ => true,
                };
                if !sent {
                    break;
                }
            }
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Stopped(id));
        });

        Ok(Self {
            process: Some(process),
            id,
            input,
            next: 1,
        })
    }

    /// Отправляет запрос и возвращает его номер: с ним придёт ответ.
    pub fn request(&mut self, method: &str, params: Value) -> u64 {
        let id = self.next;
        self.next += 1;
        self.send(
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
            None,
        );

        id
    }

    /// Отправляет уведомление: ответа на него нет.
    pub fn notify(&self, method: &str, params: Value, text: Text) {
        self.send(
            json!({"jsonrpc": "2.0", "method": method, "params": params}),
            text,
        );
    }

    fn send(&self, message: Value, text: Text) {
        // Ошибка означает, что сервер завершился: об этом сообщит событие `Stopped`.
        let _ = self.input.send((message, text));
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Сервер не переживает редактор.
        self.process
            .take()
            .into_iter()
            .for_each(crate::process::end);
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
/// потока. `custom` - команда из настроек, слова через пробел: она берётся как есть.
pub fn provide(module: usize, custom: &str) -> Result<Option<Program>, String> {
    if !custom.is_empty() {
        return Ok(Some(
            custom.split_whitespace().map(OsString::from).collect(),
        ));
    }
    let Some((_, provider)) =
        (PROVIDERS.iter()).find(|(name, _)| *name == Language::MODULES[module])
    else {
        return Ok(None);
    };
    let home = crate::dirs::home().ok_or("не задан HOME")?;
    let data = crate::dirs::data().ok_or("не задан HOME")?;

    provider(&home, &data.join("servers")).map(Some)
}

/// PHPantom: из PATH либо готовая сборка с его страницы выпусков (архив с одним файлом).
fn phpantom(home: &Path, servers: &Path) -> Result<Program, String> {
    if let Some(found) = tool("phpantom_lsp", home) {
        return Ok(vec![found.into()]);
    }
    let place = servers.join("phpantom");
    let binary = place.join("phpantom_lsp");
    if !binary.is_file() {
        let failed = |why: String| format!("языковой сервер PHP не установлен: {why}");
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
            return Err(failed("в архиве нет phpantom_lsp".into()));
        }
    }

    Ok(vec![binary.into()])
}

/// Скачивает архив PHPantom в `archive` и сверяет его SHA-256.
fn fetch(archive: &Path) -> Result<(), String> {
    let download: [&OsStr; 5] = [
        "-sfL".as_ref(),
        "-m".as_ref(),
        "300".as_ref(),
        "-o".as_ref(),
        archive.as_ref(),
    ];
    let download = download.into_iter().chain([PHPANTOM.as_ref()]);
    call("curl", &download.collect::<Vec<_>>(), None, None, INSTALL)?;
    let sum = call("sha256sum", &[archive], None, None, INSTALL)?;
    match sum.split_whitespace().next() {
        Some(PHPANTOM_SHA256) => Ok(()),
        _ => Err("контрольная сумма архива не сошлась".into()),
    }
}

/// typescript-language-server: ставится через npm в каталог серверов, запускается node.
fn typescript(home: &Path, servers: &Path) -> Result<Program, String> {
    let prefix = servers.join("typescript");
    let script = prefix.join("node_modules/typescript-language-server/lib/cli.mjs");
    let node = tool("node", home).ok_or("для языкового сервера нужен node: он не найден")?;
    if !script.exists() {
        let npm = tool("npm", home).ok_or("для установки языкового сервера нужен npm")?;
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
        call("env", &install, None, None, INSTALL).map_err(|said| {
            let last = said.trim().lines().last().unwrap_or("без объяснения");

            format!("языковой сервер не установлен: {last}")
        })?;
        if !script.exists() {
            return Err("языковой сервер не установлен: npm не положил его скрипт".into());
        }
    }

    Ok(vec![node.into(), script.into(), "--stdio".into()])
}

/// rust-analyzer: компонент rustup, ставится им же.
fn rust_analyzer(home: &Path, _: &Path) -> Result<Program, String> {
    let rustup = tool("rustup", home).ok_or("для rust-analyzer нужен rustup")?;
    let run = |arguments: &[&str]| call(&rustup, arguments, None, None, INSTALL);
    let listed = run(&["component", "list", "--installed"])?;
    if !listed.contains("rust-analyzer") {
        run(&["component", "add", "rust-analyzer"])
            .map_err(|why| format!("rust-analyzer не установлен: {why}"))?;
    }

    Ok(vec![rustup.with_file_name("rust-analyzer").into()])
}

/// Программа `name`: из PATH, из `~/.cargo/bin` либо из самой новой версии node под nvm.
/// Редактор, запущенный из меню приложений, каталогов nvm и cargo в PATH не получает.
fn tool(name: &str, home: &Path) -> Option<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    let listed = env::split_paths(&path).chain([home.join(".cargo/bin")]);
    let version = |bin: &PathBuf| {
        let name = bin
            .parent()?
            .file_name()?
            .to_str()?
            .trim_start_matches('v')
            .to_owned();

        Some(
            name.split('.')
                .map(|part| part.parse().unwrap_or(0))
                .collect::<Vec<u32>>(),
        )
    };
    let mut nvm: Vec<PathBuf> = fs::read_dir(home.join(".nvm/versions/node"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|version| version.path().join("bin"))
        .collect();
    nvm.sort_by_key(|bin| std::cmp::Reverse(version(bin)));

    listed
        .chain(nvm)
        .map(|directory| directory.join(name))
        .find(|file| file.is_file())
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
        if input.read_line(&mut header).ok()? == 0 {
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
pub fn uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_encoded_bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            uri.push(byte as char);
        } else {
            // Запись в строку не отказывает.
            let _ = write!(uri, "%{byte:02X}");
        }
    }

    uri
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

    Some(OsString::from_vec(bytes).into())
}

/// Пустой ответ на запрос сервера `method`: на `workspace/configuration` - по `null` на каждый
/// запрошенный раздел, как требует протокол, на остальные - `null`.
fn empty_reply(method: Option<&str>, params: &Value) -> Value {
    match method {
        Some("workspace/configuration") => {
            let items = params["items"].as_array().map_or(0, Vec::len);

            Value::Array(vec![Value::Null; items])
        }
        _ => Value::Null,
    }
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

/// Место `line`, `units` (в единицах UTF-16) в тексте `buffer` - в символах.
pub fn cursor(buffer: &Buffer, line: usize, units: usize) -> Cursor {
    let column = match line < buffer.line_count() {
        true => column(&buffer.line(line, 0..buffer.line_len(line)), units),
        false => units,
    };

    Cursor { line, column }
}

/// Места из ответа сервера на вопрос об определении: файл, строка и позиция в строке в единицах
/// UTF-16. Ответ - одно место, список мест или список связей с местом в `targetUri`.
pub fn locations(result: &Value) -> Vec<(PathBuf, usize, usize)> {
    let list = match result {
        Value::Array(list) => list.as_slice(),
        Value::Null => &[],
        one => std::slice::from_ref(one),
    };
    let place = |location: &Value| {
        let address = location.get("uri").or_else(|| location.get("targetUri"))?;
        let range = location
            .get("range")
            .or_else(|| location.get("targetSelectionRange"))?;
        let start = range.get("start")?;
        let number = |name: &str| Some(start.get(name)?.as_u64()? as usize);

        Some((
            path(address.as_str()?)?,
            number("line")?,
            number("character")?,
        ))
    };

    list.iter().filter_map(place).collect()
}

/// Параметры запроса `initialize`: что редактор умеет принять от сервера и настройки
/// сервера `options`.
pub fn initialize(root: &Path, options: Value) -> Value {
    json!({
        "processId": std::process::id(),
        "initializationOptions": options,
        "rootUri": uri(root),
        "workspaceFolders": [{"uri": uri(root), "name": "project"}],
        "capabilities": {
            "window": {"workDoneProgress": true},
            "textDocument": {
                "completion": {"completionItem": {"snippetSupport": true}},
                "semanticTokens": {
                    "requests": {"full": true},
                    "tokenTypes": [
                        "namespace", "class", "interface", "enum", "type", "typeParameter",
                        "parameter", "variable", "property", "function", "method", "decorator",
                        "enumMember", "keyword", "comment", "string", "number", "macro",
                        "struct", "event", "operator", "modifier", "regexp"
                    ],
                    "tokenModifiers": [],
                    "formats": ["relative"],
                },
                "definition": {"linkSupport": true},
                "implementation": {"linkSupport": true},
            },
        },
    })
}

/// Уведомление сервера о ходе работы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Progress {
    Begin,
    Report,
    End,
}

/// Вид уведомления `message` о ходе работы: `$/progress` протокола и свои уведомления
/// индексации PHPantom; `None` - уведомление не о работе.
pub fn progress(message: &Value) -> Option<Progress> {
    match message.get("method")?.as_str()? {
        "indexingStarted" => Some(Progress::Begin),
        "indexingEnded" => Some(Progress::End),
        "$/progress" => match message.pointer("/params/value/kind")?.as_str()? {
            "begin" => Some(Progress::Begin),
            "report" => Some(Progress::Report),
            "end" => Some(Progress::End),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_request_gets_a_null_per_item() {
        let params = json!({"items": [{"section": "a"}, {"section": "b"}]});
        assert_eq!(
            empty_reply(Some("workspace/configuration"), &params),
            json!([null, null])
        );
        assert_eq!(
            empty_reply(Some("client/registerCapability"), &params),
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
        let custom = provide(php, "node  /a b/x.js --stdio").unwrap().unwrap();
        assert_eq!(
            custom,
            ["node", "/a", "b/x.js", "--stdio"].map(OsString::from)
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
            address,
            "file:///home/u/%D0%BC%D0%BE%D0%B9%20%D0%BF%D1%80%D0%BE%D0%B5%D0%BA%D1%82/a%2Bb.rs"
        );
        assert_eq!(path(&address).as_deref(), Some(file));
        assert_eq!(path("file:///a%2").as_deref(), Some(Path::new("/a%2")));
        assert_eq!(path("file://localhost/a").as_deref(), Some(Path::new("/a")));
        assert_eq!(
            path("file:///%FF").unwrap().as_os_str().as_encoded_bytes(),
            b"/\xFF"
        );
        assert_eq!(path("https://x/y"), None);
    }

    #[test]
    fn definition_answer_is_read_in_all_its_shapes() {
        let start =
            json!({"start": {"line": 4, "character": 7}, "end": {"line": 4, "character": 9}});
        let one = json!({"uri": "file:///p/a.rs", "range": start});
        let link = json!({"targetUri": "file:///p/b.rs", "targetRange": start, "targetSelectionRange": start});
        let place = |name: &str| (PathBuf::from(name), 4, 7);

        assert_eq!(locations(&one), [place("/p/a.rs")]);
        assert_eq!(
            locations(&json!([one, link])),
            [place("/p/a.rs"), place("/p/b.rs")]
        );
        assert_eq!(locations(&Value::Null), []);
        assert_eq!(
            locations(&json!([{"uri": "http://x", "range": start}, 5])),
            []
        );
    }
}
