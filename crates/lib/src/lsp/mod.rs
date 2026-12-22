//! Протокол языкового сервера (LSP): кадры сообщений, адреса файлов, перевод колонок, места и ход
//! работы из ответов; параметры запуска (`initialize`) и реестр серверов (`registry`).

pub mod initialize;
pub mod problems;
mod questions;
pub mod registry;
pub mod server_features;
pub mod server_progress;
pub mod sync;

use std::{
    ffi::OsString,
    fmt::Write as _,
    io::{BufRead, Read, Write},
    path::{Path, PathBuf},
};

use lsp_types::{
    ConfigurationParams, GotoDefinitionResponse, ProgressParams, ProgressParamsValue, Uri,
    WorkDoneProgress,
    notification::Notification,
    request::{Request, WorkspaceConfiguration},
};
use pepe_core::{Buffer, TextPosition};
use serde_json::Value;

pub use questions::{LocationKind, SignatureTrigger, parse_locations};

/// Сообщение длиннее этого сервер прислать не может: поток чтения на нём останавливается.
const MAX_MESSAGE_SIZE: usize = 64 << 20;

/// Строка заголовка длиннее этого - не сообщение: поток чтения на ней останавливается.
const MAX_HEADER_LINE: u64 = 8 << 10;

/// Команда запуска языкового сервера: программа и аргументы. Пустая - у языка сервера нет.
pub type Program = Vec<OsString>;

/// Команда для показа: программа и аргументы через пробел.
pub fn shown(command: &[OsString]) -> String {
    let words: Vec<_> = command.iter().map(|word| word.to_string_lossy()).collect();

    words.join(" ")
}

/// Имя языкового сервера по команде запуска: имя файла последнего слова не ключа.
pub fn server_name(command: &[OsString]) -> Option<String> {
    let word = command
        .iter()
        .rev()
        .find(|word| !word.to_string_lossy().starts_with('-'))?;
    let name = Path::new(word).file_name()?;

    Some(name.to_string_lossy().into_owned())
}

/// Ответ `result` на запрос `R`; `None` - ответ не по протоколу, он уходит в журнал.
pub fn parse<R: Request>(result: Value) -> Option<R::Result> {
    serde_json::from_value(result)
        .inspect_err(|error| log!("ответ на {} не по протоколу: {error}", R::METHOD))
        .ok()
}

/// Пишет сообщение с заголовком длины.
pub fn write(output: &mut impl Write, message: &Value) -> std::io::Result<()> {
    let body = message.to_string();
    write!(output, "Content-Length: {}\r\n\r\n{body}", body.len())?;

    output.flush()
}

/// Читает одно сообщение: заголовки до пустой строки, затем тело указанной длины.
/// `None` - вывод закрыт или в нём не сообщение.
pub fn read(input: &mut impl BufRead) -> Option<Value> {
    let mut length = None;
    loop {
        let mut header = String::new();
        let read = input.take(MAX_HEADER_LINE).read_line(&mut header).ok()?;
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
    let mut body = vec![0; length.filter(|&length| length <= MAX_MESSAGE_SIZE)?];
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
        let digit = |at: usize| char::from(*encoded.get(at)?).to_digit(16);
        let decoded = (byte == b'%')
            .then(|| Some((digit(at + 1)? << 4 | digit(at + 2)?) as u8))
            .flatten();
        match decoded {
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
pub fn empty_reply(request: &Value) -> Value {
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
pub fn utf16_position(position: lsp_types::Position) -> TextPosition {
    TextPosition {
        line: position.line as usize,
        column: position.character as usize,
    }
}

/// Место `line`, `units` (в единицах UTF-16) в тексте `buffer` - в символах.
pub fn position_in_buffer(buffer: &Buffer, line: usize, units: usize) -> TextPosition {
    let column = match line < buffer.line_count() {
        true => column(&buffer.line(line, 0..buffer.line_len(line)), units),
        false => units,
    };

    TextPosition { line, column }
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
    use serde_json::json;

    use std::io::BufReader;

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
        assert_eq!(noise.position(), MAX_HEADER_LINE);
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
        assert_eq!(path("file:///a%+F").as_deref(), Some(Path::new("/a%+F")));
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
