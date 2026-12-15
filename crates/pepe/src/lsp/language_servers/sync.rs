//! Текст файлов у языкового сервера: открытие и правки - диапазоном, если сервер их принимает,
//! иначе целым текстом.

use std::path::PathBuf;

use lsp_types::{
    DidChangeTextDocumentParams, DidOpenTextDocumentParams, Position, PositionEncodingKind, Range,
    ServerCapabilities, TextDocumentContentChangeEvent, TextDocumentItem,
    TextDocumentSyncCapability, TextDocumentSyncKind, VersionedTextDocumentIdentifier,
    notification::{DidChangeTextDocument, DidOpenTextDocument},
};
use pepe_core::{Change, Snapshot, Spot};

use super::Service;
use crate::lang::syntax::Language;
use pepe_lib::lsp;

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

/// Единицы позиций, если сервер с возможностями `capabilities` принимает правки диапазонами
/// (`textDocumentSync.change` = 2); `None` - только весь текст.
pub(crate) fn incremental(capabilities: &ServerCapabilities) -> Option<PositionEncoding> {
    let change = match capabilities.text_document_sync.as_ref()? {
        TextDocumentSyncCapability::Kind(kind) => *kind,
        TextDocumentSyncCapability::Options(options) => options.change?,
    };
    let utf16 = PositionEncodingKind::UTF16;
    let encoding = (capabilities.position_encoding.as_ref()).unwrap_or(&utf16);
    let known = [
        (PositionEncodingKind::UTF8, PositionEncoding::Utf8),
        (PositionEncodingKind::UTF16, PositionEncoding::Utf16),
        (PositionEncodingKind::UTF32, PositionEncoding::Utf32),
    ];

    (known.into_iter())
        .find(|(kind, _)| kind == encoding)
        .map(|(_, units)| units)
        .filter(|_| change == TextDocumentSyncKind::INCREMENTAL)
}

fn position(spot: Spot, units: PositionEncoding) -> Position {
    let character = match units {
        PositionEncoding::Utf8 => spot.byte,
        PositionEncoding::Utf16 => spot.utf16,
        PositionEncoding::Utf32 => spot.chars,
    };

    Position::new(spot.line as u32, character as u32)
}

/// Правка для `didChange` от текста `known` до снимка `text` одним диапазоном в единицах
/// `units`; `joined(known, most)` - правки от `known` до снимка одной правкой, не больше `most`.
/// `None` - при любом сомнении: сервер не принимает диапазоны, правки не известны (текст
/// перечитан с диска) или их слишком много.
fn ranged(
    units: Option<PositionEncoding>,
    known: u64,
    text: &Snapshot,
    joined: impl FnOnce(u64, usize) -> Option<Change>,
) -> Option<TextDocumentContentChangeEvent> {
    let units = units?;
    let change = joined(known, MOST_CHANGES)?;
    let inserted = text.between(change.start, change.new_end);
    if inserted.len() > MOST_INSERTED {
        return None;
    }
    let range = Range::new(
        position(change.start, units),
        position(change.old_end, units),
    );

    Some(TextDocumentContentChangeEvent {
        range: Some(range),
        range_length: None,
        text: inserted,
    })
}

/// Отправляет серверу текст файла `file` из снимка `text`: открывает файл у сервера или сообщает
/// правку - диапазоном по правкам `joined` (как у `ranged`), если можно, иначе всем текстом.
pub(crate) fn send_text(
    service: &mut Service,
    file: PathBuf,
    language: Language,
    text: Snapshot,
    joined: impl FnOnce(u64, usize) -> Option<Change>,
) {
    let address = lsp::uri(&file);
    let revision = text.revision();
    match service.opened.get(&file).copied() {
        Some((known, version)) => {
            service.opened.insert(file, (revision, version + 1));
            let sync = service.abilities.sync;
            let (change, text) = match ranged(sync, known, &text, joined) {
                Some(change) => (change, None),
                None => {
                    let whole = TextDocumentContentChangeEvent {
                        range: None,
                        range_length: None,
                        text: String::new(),
                    };

                    (whole, Some((text, "/params/contentChanges/0/text")))
                }
            };
            let params = DidChangeTextDocumentParams {
                text_document: VersionedTextDocumentIdentifier::new(address, version + 1),
                content_changes: vec![change],
            };
            (service.server).notify::<DidChangeTextDocument>(params, text);
        }
        None => {
            service.opened.insert(file, (revision, 1));
            let document = TextDocumentItem::new(address, language.id().into(), 1, String::new());
            let text = Some((text, "/params/textDocument/text"));
            let params = DidOpenTextDocumentParams {
                text_document: document,
            };
            service.server.notify::<DidOpenTextDocument>(params, text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pepe_core::{Buffer, Command, Cursor, Editor};

    /// Правки буфера `buffer`, если снимок `text` - его нынешний текст.
    fn of(buffer: Option<&Buffer>, text: &Snapshot) -> impl FnOnce(u64, usize) -> Option<Change> {
        let buffer = buffer.filter(|buffer| buffer.revision() == text.revision());

        move |known, most| buffer?.joined_since(known, most)
    }

    /// Текст `text` после правки `change` с позициями в единицах `units`.
    fn applied(
        text: &str,
        change: &TextDocumentContentChangeEvent,
        units: PositionEncoding,
    ) -> String {
        let offset = |position: Position| {
            let line = position.line as usize;
            let mut units_left = position.character as usize;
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
        let range = change.range.unwrap();
        let (start, end) = (offset(range.start), offset(range.end));

        [&text[..start], &change.text, &text[end..]].concat()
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
                let change =
                    ranged(Some(units), known, &snapshot, of(Some(buffer), &snapshot)).unwrap();
                assert_eq!(
                    applied(old, &change, units),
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
        assert!(ranged(units, known, &now, of(Some(buffer), &now)).is_some());
        assert_eq!(ranged(None, known, &now, of(Some(buffer), &now)), None);
        assert_eq!(ranged(units, known, &now, of(None, &now)), None);
        assert_eq!(
            ranged(units, known, &before, of(Some(buffer), &before)),
            None
        );
        // Перечитанный с диска текст правок не помнит.
        let reread = Buffer::open(&path).unwrap();
        assert_eq!(
            ranged(
                units,
                known,
                &reread.snapshot(),
                of(Some(&reread), &reread.snapshot())
            ),
            None
        );
        let big = "я".repeat(MOST_INSERTED);
        editor.apply(Command::Insert(big));
        let buffer = editor.buffer();
        assert_eq!(
            ranged(
                units,
                known,
                &buffer.snapshot(),
                of(Some(buffer), &buffer.snapshot())
            ),
            None
        );
    }

    /// `textDocumentSync` - число или `TextDocumentSyncOptions`, `positionEncoding` - любая
    /// строка, по умолчанию UTF-16.
    #[test]
    fn ranges_are_taken_only_with_a_known_position_encoding() {
        use serde_json::{Value, json};
        let caps = |sync: Value, encoding: Value| {
            let caps = json!({"textDocumentSync": sync, "positionEncoding": encoding});

            incremental(&serde_json::from_value(caps).unwrap())
        };
        assert_eq!(caps(json!(2), Value::Null), Some(PositionEncoding::Utf16));
        assert_eq!(
            caps(json!({"openClose": true, "change": 2}), json!("utf-8")),
            Some(PositionEncoding::Utf8)
        );
        assert_eq!(
            caps(json!(2), json!("utf-32")),
            Some(PositionEncoding::Utf32)
        );
        assert_eq!(caps(json!({"change": 1}), Value::Null), None);
        assert_eq!(caps(json!({"openClose": true}), Value::Null), None);
        assert_eq!(caps(json!(0), Value::Null), None);
        assert_eq!(caps(json!(2), json!("utf-7")), None);
        assert_eq!(caps(Value::Null, Value::Null), None);
    }
}
