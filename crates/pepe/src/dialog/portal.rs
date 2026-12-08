//! Выбор папки через `xdg-desktop-portal`: свой минимальный клиент сессионной шины D-Bus.

use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Read, Write},
    net::Shutdown,
    os::{
        linux::net::SocketAddrExt,
        unix::{
            ffi::OsStringExt,
            fs::MetadataExt,
            net::{SocketAddr, UnixStream},
        },
    },
    path::PathBuf,
    sync::Mutex,
};

use super::{Dialog, Shown};

const BUS: &str = "org.freedesktop.DBus";
const PORTAL: &str = "org.freedesktop.portal.Desktop";
const REQUEST: &str = "org.freedesktop.portal.Request";
/// Окончание пути объекта запроса: одновременно показан один диалог.
const TOKEN: &str = "pepe";
const NO_REPLY: u8 = 1;
const RETURN: u8 = 2;
const ERROR: u8 = 3;
const SIGNAL: u8 = 4;
const HELLO: u32 = 1;
const OPEN: u32 = 3;
/// Предел длины сообщения по спецификации D-Bus.
const LIMIT: usize = 1 << 27;

pub(super) enum Portal {
    /// Нет сессионной шины, службы портала или его интерфейса.
    Absent,
    /// `None` - каталог не выбран.
    Chosen(Option<PathBuf>),
    /// Портал показал диалог и оборвал связь.
    Broken(String),
}

/// Показывает диалог портала и ждёт ответа.
pub(super) fn choose(shown: &Mutex<Shown>) -> Portal {
    let mut bus = {
        let mut shown = match shown.lock() {
            Ok(shown) => shown,
            Err(error) => return Portal::Broken(error.to_string()),
        };
        if shown.closed {
            return Portal::Chosen(None);
        }
        let Some(bus) = connect() else {
            return Portal::Absent;
        };
        let Ok(copy) = bus.try_clone() else {
            return Portal::Absent;
        };
        shown.dialog = Some(Dialog::Portal {
            bus: copy,
            request: None,
        });
        bus
    };
    let answer = talk(&mut bus, shown);
    let Ok(mut shown) = shown.lock() else {
        return answer;
    };
    if shown.closed {
        return Portal::Chosen(None);
    }
    shown.dialog = None;

    answer
}

/// Убирает показанный диалог и рвёт связь: ожидающий ответа `choose` получает конец потока.
pub(super) fn close(bus: &UnixStream, request: Option<&str>) {
    if let Some(request) = request {
        let close = Call {
            to: PORTAL,
            path: request,
            interface: REQUEST,
            member: "Close",
            signature: "",
            body: Vec::new(),
        };
        let _ = (&*bus).write_all(&close.bytes(OPEN + 1, NO_REPLY));
    }
    let _ = bus.shutdown(Shutdown::Both);
}

fn talk(bus: &mut UnixStream, shown: &Mutex<Shown>) -> Portal {
    let Ok(name) = hello(bus) else {
        return Portal::Absent;
    };
    let request = format!(
        "/org/freedesktop/portal/desktop/request/{}/{TOKEN}",
        name.trim_start_matches(':').replace('.', "_")
    );
    {
        let Ok(mut shown) = shown.lock() else {
            return Portal::Absent;
        };
        if shown.closed {
            return Portal::Chosen(None);
        }
        if let Some(Dialog::Portal { request: path, .. }) = &mut shown.dialog {
            *path = Some(request.clone());
        }
        // Запись под замком: `close` пишет в тот же поток.
        if bus.write_all(&open().bytes(OPEN, 0)).is_err() {
            return Portal::Absent;
        }
    }
    let mut handle = None;
    loop {
        let message = match read(bus) {
            Ok(message) => message,
            Err(_) if handle.is_none() => return Portal::Absent,
            Err(error) => return Portal::Broken(format!("портал выбора папки: {error}")),
        };
        let known = handle.clone();
        if let Some(answer) = step(&message, &request, &mut handle) {
            return answer;
        }
        if handle != known
            && let Ok(mut shown) = shown.lock()
            && let Some(Dialog::Portal { request: path, .. }) = &mut shown.dialog
        {
            path.clone_from(&handle);
        }
    }
}

/// Разбор сообщения после вызова `OpenFile`; `handle` - путь запроса из ответа на вызов.
fn step(message: &Message, request: &str, handle: &mut Option<String>) -> Option<Portal> {
    match message.kind {
        ERROR if message.reply == Some(OPEN) => Some(Portal::Absent),
        RETURN if message.reply == Some(OPEN) => {
            *handle = message.body().str().map(String::from);
            None
        }
        SIGNAL
            if message.interface == REQUEST
                && message.member == "Response"
                && (message.path == request || handle.as_deref() == Some(&message.path)) =>
        {
            Some(Portal::Chosen(response(message.body())))
        }
        _ => None,
    }
}

/// Каталог из тела сигнала `Response` (`ua{sv}`): код 0 и первый адрес из `uris`.
fn response(mut body: In) -> Option<PathBuf> {
    if body.u32()? != 0 {
        return None;
    }
    let end = body.array(8)?;
    while body.pos < end {
        body.align(8);
        let key = body.str()?;
        let signature = body.signature()?;
        if key == "uris" && signature == b"as" {
            let end = body.array(4)?;
            return (body.pos < end)
                .then(|| body.str())
                .flatten()
                .and_then(uri_path);
        }
        body.skip(signature)?;
    }

    None
}

/// Локальный путь из адреса `file://` с раскодированными процентами.
fn uri_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }

    Some(OsString::from_vec(unescape(rest)?).into())
}

fn unescape(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = text.get(at + 1..at + 3)?;
            if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return None;
            }
            out.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }

    Some(out)
}

fn connect() -> Option<UnixStream> {
    let address = env::var("DBUS_SESSION_BUS_ADDRESS").ok()?;

    address
        .split(';')
        .filter_map(socket)
        .find_map(|socket| UnixStream::connect_addr(&socket).ok())
}

/// Сокет из одного адреса шины: `unix:path=...` или `unix:abstract=...`.
fn socket(address: &str) -> Option<SocketAddr> {
    let pairs = address.strip_prefix("unix:")?.split(',');

    pairs
        .filter_map(|pair| pair.split_once('='))
        .find_map(|(key, value)| {
            let value = unescape(value)?;
            match key {
                "path" => SocketAddr::from_pathname(OsString::from_vec(value)).ok(),
                "abstract" => SocketAddr::from_abstract_name(value).ok(),
                _ => None,
            }
        })
}

/// Вход на шину, подписка на ответы запросов портала; возвращает своё имя на шине.
fn hello(bus: &mut UnixStream) -> io::Result<String> {
    let uid = fs::metadata("/proc/self")?.uid().to_string();
    let hex: String = uid.bytes().map(|byte| format!("{byte:02x}")).collect();
    bus.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes())?;
    if !line(bus)?.starts_with(b"OK ") {
        return Err(invalid());
    }
    let bus_call = |member, signature, body| Call {
        to: BUS,
        path: "/org/freedesktop/DBus",
        interface: BUS,
        member,
        signature,
        body,
    };
    let mut rule = Out::default();
    rule.str("type='signal',interface='org.freedesktop.portal.Request',member='Response'");
    let mut out = b"BEGIN\r\n".to_vec();
    out.extend(bus_call("Hello", "", Vec::new()).bytes(HELLO, 0));
    out.extend(bus_call("AddMatch", "s", rule.0).bytes(HELLO + 1, NO_REPLY));
    bus.write_all(&out)?;
    loop {
        let message = read(bus)?;
        if message.kind == ERROR && message.reply == Some(HELLO) {
            return Err(invalid());
        }
        if message.kind == RETURN && message.reply == Some(HELLO) {
            return message.body().str().map(String::from).ok_or_else(invalid);
        }
    }
}

/// Строка ответа при входе на шину.
fn line(bus: &mut UnixStream) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    let mut byte = [0];
    while !line.ends_with(b"\r\n") {
        bus.read_exact(&mut byte)?;
        line.push(byte[0]);
        if line.len() > 512 {
            return Err(invalid());
        }
    }

    Ok(line)
}

fn open() -> Call<'static> {
    let mut body = Out::default();
    body.str("");
    body.str("Открыть папку");
    body.array(8, |out| {
        out.align(8);
        out.str("handle_token");
        out.signature("s");
        out.str(TOKEN);
        out.align(8);
        out.str("directory");
        out.signature("b");
        out.u32(1);
    });

    Call {
        to: PORTAL,
        path: "/org/freedesktop/portal/desktop",
        interface: "org.freedesktop.portal.FileChooser",
        member: "OpenFile",
        signature: "ssa{sv}",
        body: body.0,
    }
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "неверный ответ шины D-Bus")
}

/// Вызов метода.
struct Call<'a> {
    to: &'a str,
    path: &'a str,
    interface: &'a str,
    member: &'a str,
    signature: &'a str,
    body: Vec<u8>,
}

impl Call<'_> {
    fn bytes(&self, serial: u32, flags: u8) -> Vec<u8> {
        let mut out = Out::default();
        out.0.extend([b'l', 1, flags, 1]);
        out.u32(self.body.len() as u32);
        out.u32(serial);
        let fields = [
            (1, "o", self.path),
            (2, "s", self.interface),
            (3, "s", self.member),
            (6, "s", self.to),
            (8, "g", self.signature),
        ];
        out.array(8, |out| {
            for (code, kind, value) in fields.into_iter().filter(|field| !field.2.is_empty()) {
                out.align(8);
                out.0.push(code);
                out.signature(kind);
                if kind == "g" {
                    out.signature(value);
                } else {
                    out.str(value);
                }
            }
        });
        out.align(8);
        out.0.extend(&self.body);

        out.0
    }
}

/// Запись значений D-Bus в порядке байтов little-endian.
#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn align(&mut self, size: usize) {
        self.0.resize(self.0.len().next_multiple_of(size), 0);
    }

    fn u32(&mut self, value: u32) {
        self.align(4);
        self.0.extend(value.to_le_bytes());
    }

    fn str(&mut self, text: &str) {
        self.u32(text.len() as u32);
        self.0.extend(text.as_bytes());
        self.0.push(0);
    }

    fn signature(&mut self, text: &str) {
        self.0.push(text.len() as u8);
        self.0.extend(text.as_bytes());
        self.0.push(0);
    }

    /// Массив с выравниванием элементов `size`: длина дописывается после элементов.
    fn array(&mut self, size: usize, items: impl FnOnce(&mut Self)) {
        self.u32(0);
        let at = self.0.len() - 4;
        self.align(size);
        let start = self.0.len();
        items(self);
        let length = (self.0.len() - start) as u32;
        self.0[at..at + 4].copy_from_slice(&length.to_le_bytes());
    }
}

/// Принятое сообщение: из заголовка нужные поля.
struct Message {
    kind: u8,
    big: bool,
    reply: Option<u32>,
    path: String,
    interface: String,
    member: String,
    body: Vec<u8>,
}

impl Message {
    fn body(&self) -> In<'_> {
        In {
            data: &self.body,
            pos: 0,
            big: self.big,
        }
    }
}

fn read(bus: &mut UnixStream) -> io::Result<Message> {
    let mut head = [0; 16];
    bus.read_exact(&mut head)?;
    let mut fixed = In {
        data: &head,
        pos: 4,
        big: head[0] == b'B',
    };
    let body = fixed.u32().ok_or_else(invalid)? as usize;
    fixed.pos = 12;
    let fields = fixed.u32().ok_or_else(invalid)? as usize;
    let length = 16 + fields.next_multiple_of(8) + body;
    if length > LIMIT {
        return Err(invalid());
    }
    let mut data = head.to_vec();
    data.resize(length, 0);
    bus.read_exact(&mut data[16..])?;

    parse(&data).ok_or_else(invalid)
}

fn parse(data: &[u8]) -> Option<Message> {
    let big = match data.first()? {
        b'l' => false,
        b'B' => true,
        _ => return None,
    };
    let mut message = Message {
        kind: *data.get(1)?,
        big,
        reply: None,
        path: String::new(),
        interface: String::new(),
        member: String::new(),
        body: Vec::new(),
    };
    let mut fields = In { data, pos: 12, big };
    let end = fields.array(8)?;
    while fields.pos < end {
        fields.align(8);
        let code = *fields.take(1)?.first()?;
        let signature = fields.signature()?;
        match (code, signature) {
            (1, b"o") => message.path = fields.str()?.into(),
            (2, b"s") => message.interface = fields.str()?.into(),
            (3, b"s") => message.member = fields.str()?.into(),
            (5, b"u") => message.reply = Some(fields.u32()?),
            _ => fields.skip(signature)?,
        }
    }
    fields.align(8);
    message.body = data.get(fields.pos..)?.to_vec();

    Some(message)
}

/// Чтение значений D-Bus; выравнивание считается от начала `data`.
struct In<'a> {
    data: &'a [u8],
    pos: usize,
    big: bool,
}

impl<'a> In<'a> {
    fn align(&mut self, size: usize) {
        self.pos = self.pos.next_multiple_of(size);
    }

    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let bytes = self.data.get(self.pos..self.pos.checked_add(length)?)?;
        self.pos += length;

        Some(bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.align(4);
        let bytes = self.take(4)?.try_into().ok()?;

        Some(match self.big {
            true => u32::from_be_bytes(bytes),
            false => u32::from_le_bytes(bytes),
        })
    }

    fn str(&mut self) -> Option<&'a str> {
        let length = self.u32()? as usize;
        let text = self.take(length)?;
        self.take(1)?;

        std::str::from_utf8(text).ok()
    }

    fn signature(&mut self) -> Option<&'a [u8]> {
        let length = *self.take(1)?.first()? as usize;
        let text = self.take(length)?;
        self.take(1)?;

        Some(text)
    }

    /// Длина массива и выравнивание к его элементам; возвращает конец массива.
    fn array(&mut self, size: usize) -> Option<usize> {
        let length = self.u32()? as usize;
        self.align(size);
        let end = self.pos.checked_add(length)?;

        (end <= self.data.len()).then_some(end)
    }

    /// Пропускает значения по сигнатуре.
    fn skip(&mut self, mut signature: &[u8]) -> Option<()> {
        while let Some(&code) = signature.first() {
            let length = single(signature)?;
            match code {
                b'y' => self.pos += 1,
                b'n' | b'q' => self.pos = self.pos.next_multiple_of(2) + 2,
                b'b' | b'i' | b'u' | b'h' => self.pos = self.pos.next_multiple_of(4) + 4,
                b'x' | b't' | b'd' => self.pos = self.pos.next_multiple_of(8) + 8,
                b's' | b'o' => {
                    self.str()?;
                }
                b'g' => {
                    self.signature()?;
                }
                b'v' => {
                    let inner = self.signature()?;
                    self.skip(inner)?;
                }
                b'a' => self.pos = self.array(alignment(*signature.get(1)?))?,
                b'(' | b'{' => {
                    self.align(8);
                    self.skip(&signature[1..length - 1])?;
                }
                _ => return None,
            }
            signature = &signature[length..];
        }

        (self.pos <= self.data.len()).then_some(())
    }
}

/// Длина первого полного типа в сигнатуре.
fn single(signature: &[u8]) -> Option<usize> {
    match *signature.first()? {
        b'a' => Some(1 + single(&signature[1..])?),
        b'(' | b'{' => {
            let mut depth = 0;
            for (at, code) in signature.iter().enumerate() {
                match code {
                    b'(' | b'{' => depth += 1,
                    b')' | b'}' => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            None
        }
        _ => Some(1),
    }
}

fn alignment(code: u8) -> usize {
    match code {
        b'y' | b'g' | b'v' => 1,
        b'n' | b'q' => 2,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signal(path: &str, body: Vec<u8>) -> Message {
        Message {
            kind: SIGNAL,
            big: false,
            reply: None,
            path: path.into(),
            interface: REQUEST.into(),
            member: "Response".into(),
            body,
        }
    }

    /// Тело `Response`: код и словарь с лишним ключом перед `uris`.
    fn answer(code: u32, uris: &[&str]) -> Vec<u8> {
        let mut body = Out::default();
        body.u32(code);
        body.array(8, |out| {
            out.align(8);
            out.str("choices");
            out.signature("a(ss)");
            out.array(8, |out| {
                out.align(8);
                out.str("a");
                out.str("b");
            });
            out.align(8);
            out.str("current_filter");
            out.signature("v");
            out.signature("t");
            out.align(8);
            out.0.extend(7u64.to_le_bytes());
            out.align(8);
            out.str("uris");
            out.signature("as");
            out.array(4, |out| uris.iter().for_each(|uri| out.str(uri)));
        });

        body.0
    }

    #[test]
    fn uri_becomes_a_local_path() {
        assert_eq!(
            uri_path("file:///home/u/my%20dir"),
            Some("/home/u/my dir".into())
        );
        assert_eq!(uri_path("file:///tmp/%D0%BF"), Some("/tmp/п".into()));
        assert_eq!(uri_path("file://localhost/srv"), Some("/srv".into()));
        assert_eq!(
            uri_path("file:///a%FF")
                .unwrap()
                .as_os_str()
                .as_encoded_bytes(),
            b"/a\xff"
        );
        assert_eq!(uri_path("file:///a%2"), None);
        assert_eq!(uri_path("file:///a%zz"), None);
        assert_eq!(uri_path("file://host/srv"), None);
        assert_eq!(uri_path("sftp://host/srv"), None);
    }

    #[test]
    fn response_gives_the_first_uri_or_nothing() {
        let request = "/org/freedesktop/portal/desktop/request/1_5/pepe";
        let chosen = |body| match step(&signal(request, body), request, &mut None) {
            Some(Portal::Chosen(chosen)) => chosen,
            _ => panic!("ответ портала не разобран"),
        };
        assert_eq!(
            chosen(answer(0, &["file:///srv/a%20b", "file:///x"])),
            Some("/srv/a b".into())
        );
        assert_eq!(chosen(answer(1, &[])), None);
        assert_eq!(chosen(answer(2, &["file:///srv"])), None);
        assert_eq!(chosen(answer(0, &[])), None);
        assert_eq!(chosen(answer(0, &["https://x/srv"])), None);
    }

    #[test]
    fn portal_error_falls_back_and_other_requests_are_ignored() {
        let request = "/org/freedesktop/portal/desktop/request/1_5/pepe";
        let mut handle = None;
        let error = Message {
            kind: ERROR,
            reply: Some(OPEN),
            ..signal("", Vec::new())
        };
        assert!(matches!(
            step(&error, request, &mut handle),
            Some(Portal::Absent)
        ));

        let mut path = Out::default();
        path.str("/old/handle");
        let reply = Message {
            kind: RETURN,
            reply: Some(OPEN),
            ..signal("", path.0)
        };
        assert!(step(&reply, request, &mut handle).is_none());
        assert_eq!(handle.as_deref(), Some("/old/handle"));
        assert!(
            step(
                &signal("/other", answer(0, &["file:///"])),
                request,
                &mut handle
            )
            .is_none()
        );
        assert!(matches!(
            step(
                &signal("/old/handle", answer(0, &["file:///"])),
                request,
                &mut handle
            ),
            Some(Portal::Chosen(Some(_)))
        ));
    }

    #[test]
    fn call_survives_the_wire() {
        let message = parse(&open().bytes(OPEN, 0)).unwrap();
        assert_eq!(message.kind, 1);
        assert_eq!(message.path, "/org/freedesktop/portal/desktop");
        assert_eq!(message.interface, "org.freedesktop.portal.FileChooser");
        assert_eq!(message.member, "OpenFile");
        let mut body = message.body();
        assert_eq!(body.str(), Some(""));
        assert_eq!(body.str(), Some("Открыть папку"));
        assert_eq!(body.skip(b"a{sv}"), Some(()));
        assert_eq!(body.pos, body.data.len());
    }

    #[test]
    fn bus_address_names_a_socket() {
        let path = socket("unix:path=/run/user/1000/bus").unwrap();
        assert_eq!(path.as_pathname(), Some("/run/user/1000/bus".as_ref()));
        let name = socket("unix:abstract=/tmp/dbus-x%2cy,guid=1").unwrap();
        assert_eq!(name.as_abstract_name(), Some(&b"/tmp/dbus-x,y"[..]));
        assert!(socket("tcp:host=localhost,port=1").is_none());
        assert!(socket("unix:runtime=yes").is_none());
    }
}
