//! Текст файлов у языкового сервера: открытие и правки - диапазоном, если сервер их принимает,
//! иначе целым текстом.

use std::path::PathBuf;

use pepe_core::{Buffer, Snapshot, Spot};
use serde_json::{Value, json};

use super::Service;
use crate::{lang::syntax::Language, lsp};

/// Единицы позиции в строке, которыми считает сервер (`positionEncoding`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PositionEncoding {
    Utf8,
    Utf16,
    Utf32,
}

/// Правок с прошлой отправки больше этого - серверу уходит весь текст.
const MOST_CHANGES: usize = 256;
/// Вставленный текст длиннее этого, в байтах, - тоже весь текст.
const MOST_INSERTED: usize = 64 << 10;

/// Единицы позиций, если сервер из ответа на `initialize` с возможностями `capabilities`
/// принимает правки диапазонами (`textDocumentSync.change` = 2); `None` - только весь текст.
pub(crate) fn incremental(capabilities: &Value) -> Option<PositionEncoding> {
    let sync = capabilities.get("textDocumentSync")?;
    let change = sync.as_u64().or_else(|| sync.get("change")?.as_u64())?;
    let encoding = capabilities.get("positionEncoding").and_then(Value::as_str);
    match (change, encoding.unwrap_or("utf-16")) {
        (2, "utf-8") => Some(PositionEncoding::Utf8),
        (2, "utf-16") => Some(PositionEncoding::Utf16),
        (2, "utf-32") => Some(PositionEncoding::Utf32),
        _ => None,
    }
}

fn position(spot: Spot, units: PositionEncoding) -> Value {
    let character = match units {
        PositionEncoding::Utf8 => spot.byte,
        PositionEncoding::Utf16 => spot.utf16,
        PositionEncoding::Utf32 => spot.chars,
    };

    json!({"line": spot.line, "character": character})
}

/// Правка для `didChange` от текста `known` до снимка `text` буфера `buffer` одним диапазоном
/// в единицах `units`; `None` - при любом сомнении: сервер не принимает диапазоны, снимок не
/// нынешний текст буфера, буфер не помнит правок (перечитан с диска) или их слишком много.
fn ranged(
    units: Option<PositionEncoding>,
    known: u64,
    text: &Snapshot,
    buffer: Option<&Buffer>,
) -> Option<Value> {
    let units = units?;
    let buffer = buffer.filter(|buffer| buffer.revision() == text.revision())?;
    let change = buffer.joined_since(known, MOST_CHANGES)?;
    let inserted = text.between(change.start, change.new_end);
    if inserted.len() > MOST_INSERTED {
        return None;
    }
    let range = json!({
        "start": position(change.start, units),
        "end": position(change.old_end, units),
    });

    Some(json!([{"range": range, "text": inserted}]))
}

/// Отправляет серверу текст файла `file` из снимка `text`: открывает файл у сервера или сообщает
/// правку - диапазоном по правкам буфера `buffer`, если можно, иначе всем текстом.
pub(crate) fn send_text(
    service: &mut Service,
    file: PathBuf,
    language: Language,
    text: Snapshot,
    buffer: Option<&Buffer>,
) {
    let address = lsp::uri(&file);
    let revision = text.revision();
    match service.opened.get(&file).copied() {
        Some((known, version)) => {
            service.opened.insert(file, (revision, version + 1));
            let document = json!({"uri": address, "version": version + 1});
            let sync = service.abilities.sync;
            let (changes, text) = match ranged(sync, known, &text, buffer) {
                Some(changes) => (changes, None),
                None => (
                    json!([{"text": ""}]),
                    Some((text, "/params/contentChanges/0/text")),
                ),
            };
            let params = json!({"textDocument": document, "contentChanges": changes});
            service
                .server
                .notify("textDocument/didChange", params, text);
        }
        None => {
            service.opened.insert(file, (revision, 1));
            let document =
                json!({"uri": address, "languageId": language.id(), "version": 1, "text": ""});
            let text = Some((text, "/params/textDocument/text"));
            service.server.notify(
                "textDocument/didOpen",
                json!({"textDocument": document}),
                text,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pepe_core::{Command, Cursor, Editor};

    /// Текст `text` после правки `change` с позициями в единицах `units`.
    fn applied(text: &str, change: &Value, units: PositionEncoding) -> String {
        let offset = |position: &Value| {
            let line = position["line"].as_u64().unwrap() as usize;
            let mut units_left = position["character"].as_u64().unwrap() as usize;
            let start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
            let mut at = start;
            for char in text[start..].chars() {
                if units_left == 0 {
                    break;
                }
                units_left -= match units {
                    PositionEncoding::Utf8 => char.len_utf8(),
                    PositionEncoding::Utf16 => char.len_utf16(),
                    PositionEncoding::Utf32 => 1,
                };
                at += char.len_utf8();
            }

            at
        };
        let (start, end) = (
            offset(&change["range"]["start"]),
            offset(&change["range"]["end"]),
        );

        [
            &text[..start],
            change["text"].as_str().unwrap(),
            &text[end..],
        ]
        .concat()
    }

    #[test]
    fn sent_range_turns_the_old_text_into_the_new() {
        let old = "привет 😀 мир\r\nвторая 😀😀\r\nтретья\r\n";
        let at = |line, column| Cursor { line, column };
        let edits = [
            (at(0, 8), at(0, 8), "x"),
            (at(1, 7), at(1, 9), "ё\r\n😀"),
            (at(0, 0), at(0, 2), ""),
            (at(3, 6), at(4, 0), "конец"),
            (at(0, 5), at(1, 3), "😀"),
        ];
        for units in [
            PositionEncoding::Utf8,
            PositionEncoding::Utf16,
            PositionEncoding::Utf32,
        ] {
            for count in 1..=edits.len() {
                let dir = crate::infra::util::TempDir::new("sync");
                let path = dir.join("a.txt");
                std::fs::write(&path, old).unwrap();
                let mut editor = Editor::new(Buffer::open(&path).unwrap());
                let known = editor.buffer().revision();
                for &(from, to, text) in &edits[..count] {
                    editor.apply(Command::Replace(vec![(from, to, text.into())]));
                }
                let buffer = editor.buffer();
                let snapshot = buffer.snapshot();
                let changes = ranged(Some(units), known, &snapshot, Some(buffer)).unwrap();
                assert_eq!(
                    applied(old, &changes[0], units),
                    snapshot.text(),
                    "{units:?} {count}"
                );
            }
        }
    }

    #[test]
    fn whole_text_goes_when_in_doubt() {
        let dir = crate::infra::util::TempDir::new("sync-doubt");
        let path = dir.join("a.txt");
        std::fs::write(&path, "а\n").unwrap();
        let mut editor = Editor::new(Buffer::open(&path).unwrap());
        let known = editor.buffer().revision();
        let before = editor.buffer().snapshot();
        editor.apply(Command::Type("б".into()));
        let buffer = editor.buffer();
        let now = buffer.snapshot();
        let units = Some(PositionEncoding::Utf16);
        assert!(ranged(units, known, &now, Some(buffer)).is_some());
        assert_eq!(ranged(None, known, &now, Some(buffer)), None);
        assert_eq!(ranged(units, known, &now, None), None);
        assert_eq!(ranged(units, known, &before, Some(buffer)), None);
        // Перечитанный с диска текст правок не помнит.
        let reread = Buffer::open(&path).unwrap();
        assert_eq!(
            ranged(units, known, &reread.snapshot(), Some(&reread)),
            None
        );
        let big = "я".repeat(MOST_INSERTED);
        editor.apply(Command::Insert(big));
        let buffer = editor.buffer();
        assert_eq!(ranged(units, known, &buffer.snapshot(), Some(buffer)), None);
    }

    #[test]
    fn ranges_are_taken_only_with_a_known_position_encoding() {
        let caps = |sync: Value, encoding: Value| json!({"textDocumentSync": sync, "positionEncoding": encoding});
        assert_eq!(
            incremental(&caps(json!(2), Value::Null)),
            Some(PositionEncoding::Utf16)
        );
        assert_eq!(
            incremental(&caps(json!({"change": 2}), json!("utf-8"))),
            Some(PositionEncoding::Utf8)
        );
        assert_eq!(incremental(&caps(json!({"change": 1}), Value::Null)), None);
        assert_eq!(incremental(&caps(json!(2), json!("utf-7"))), None);
        assert_eq!(incremental(&json!({})), None);
    }
}
