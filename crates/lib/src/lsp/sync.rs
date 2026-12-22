//! Готовит правку текста для языкового сервера: диапазоном в единицах сервера, если он такие правки
//! принимает.

use lsp_types::{
    Position, PositionEncodingKind, Range, ServerCapabilities, TextDocumentContentChangeEvent,
    TextDocumentSyncCapability, TextDocumentSyncKind,
};
use pepe_core::{EditPoint, Snapshot, TextChange};

/// Единицы, в которых сервер считает позицию в строке (`positionEncoding`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PositionEncoding {
    Utf8,
    Utf16,
    Utf32,
}

/// Если с прошлой отправки накопилось больше правок, серверу уходит весь текст.
const MAX_SYNC_CHANGES: usize = 256;
/// Если вставлено больше байт, серверу тоже уходит весь текст.
const MAX_SYNC_INSERTED: usize = 64 << 10;

/// Единицы позиций, если сервер с возможностями `capabilities` принимает правки диапазонами
/// (`textDocumentSync.change` = 2); `None` - он принимает только весь текст.
pub fn incremental(capabilities: &ServerCapabilities) -> Option<PositionEncoding> {
    let change = match capabilities.text_document_sync.as_ref()? {
        TextDocumentSyncCapability::Kind(kind) => *kind,
        TextDocumentSyncCapability::Options(options) => options.change?,
    };
    let utf16 = PositionEncodingKind::UTF16;
    let encoding = (capabilities.position_encoding.as_ref()).unwrap_or(&utf16);
    let encodings = [
        (PositionEncodingKind::UTF8, PositionEncoding::Utf8),
        (PositionEncodingKind::UTF16, PositionEncoding::Utf16),
        (PositionEncodingKind::UTF32, PositionEncoding::Utf32),
    ];

    (encodings.into_iter())
        .find(|(kind, _)| kind == encoding)
        .map(|(_, units)| units)
        .filter(|_| change == TextDocumentSyncKind::INCREMENTAL)
}

fn position(point: EditPoint, units: PositionEncoding) -> Position {
    let character = match units {
        PositionEncoding::Utf8 => point.byte,
        PositionEncoding::Utf16 => point.utf16,
        PositionEncoding::Utf32 => point.chars,
    };

    Position::new(point.line as u32, character as u32)
}

/// Правка для `didChange` одним диапазоном в единицах `units`: от ревизии `sent_revision`, которую
/// сервер уже получил, до снимка `text`. `combined_change` объединяет все правки между ними в одну,
/// если их не больше заданного числа. `None` - нужно слать весь текст: сервер не принимает
/// диапазоны, правки неизвестны (текст перечитан с диска) или их слишком много.
pub fn range_change(
    units: Option<PositionEncoding>,
    sent_revision: u64,
    text: &Snapshot,
    combined_change: impl FnOnce(u64, usize) -> Option<TextChange>,
) -> Option<TextDocumentContentChangeEvent> {
    let units = units?;
    let change = combined_change(sent_revision, MAX_SYNC_CHANGES)?;
    let inserted = text.between(change.start, change.new_end);
    if inserted.len() > MAX_SYNC_INSERTED {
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

#[cfg(test)]
mod tests {
    use super::*;
    use pepe_core::{Buffer, Command, Editor, TextPosition};

    /// Объединённая правка буфера `buffer`, если снимок `text` - его нынешний текст.
    fn of(
        buffer: Option<&Buffer>,
        text: &Snapshot,
    ) -> impl FnOnce(u64, usize) -> Option<TextChange> {
        let buffer = buffer.filter(|buffer| buffer.revision() == text.revision());

        move |sent_revision, max_changes| buffer?.combined_change_since(sent_revision, max_changes)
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
            let mut end_index = start;
            for char in text[start..].chars() {
                if units_left == 0 {
                    break;
                }
                units_left -= match units {
                    PositionEncoding::Utf8 => char.len_utf8(),
                    PositionEncoding::Utf16 => char.len_utf16(),
                    PositionEncoding::Utf32 => 1,
                };
                end_index += char.len_utf8();
            }

            end_index
        };
        let range = change.range.unwrap();
        let (start, end) = (offset(range.start), offset(range.end));

        [&text[..start], &change.text, &text[end..]].concat()
    }

    #[test]
    fn sent_range_turns_the_old_text_into_the_new() {
        let old = "привет 😀 мир\r\nвторая 😀😀\r\nтретья\r\n";
        let position = |line, column| TextPosition { line, column };
        let edits = [
            (position(0, 8), position(0, 8), "x"),
            (position(1, 7), position(1, 9), "ё\r\n😀"),
            (position(0, 0), position(0, 2), ""),
            (position(3, 6), position(4, 0), "конец"),
            (position(0, 5), position(1, 3), "😀"),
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
                let sent_revision = editor.buffer().revision();
                for &(start, end, text) in &edits[..count] {
                    editor.apply(Command::Replace(vec![(start, end, text.into())]));
                }
                let buffer = editor.buffer();
                let snapshot = buffer.snapshot();
                let change = range_change(
                    Some(units),
                    sent_revision,
                    &snapshot,
                    of(Some(buffer), &snapshot),
                )
                .unwrap();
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
        let sent_revision = editor.buffer().revision();
        let before = editor.buffer().snapshot();
        editor.apply(Command::Type("б".into()));
        let buffer = editor.buffer();
        let after = buffer.snapshot();
        let units = Some(PositionEncoding::Utf16);
        assert!(range_change(units, sent_revision, &after, of(Some(buffer), &after)).is_some());
        assert_eq!(
            range_change(None, sent_revision, &after, of(Some(buffer), &after)),
            None
        );
        assert_eq!(
            range_change(units, sent_revision, &after, of(None, &after)),
            None
        );
        assert_eq!(
            range_change(units, sent_revision, &before, of(Some(buffer), &before)),
            None
        );
        // Текст, перечитанный с диска, прежних правок не помнит.
        let reread = Buffer::open(&path).unwrap();
        assert_eq!(
            range_change(
                units,
                sent_revision,
                &reread.snapshot(),
                of(Some(&reread), &reread.snapshot())
            ),
            None
        );
        let big = "я".repeat(MAX_SYNC_INSERTED);
        editor.apply(Command::Insert(big));
        let buffer = editor.buffer();
        assert_eq!(
            range_change(
                units,
                sent_revision,
                &buffer.snapshot(),
                of(Some(buffer), &buffer.snapshot())
            ),
            None
        );
    }

    /// Сервер задаёт `textDocumentSync` числом или `TextDocumentSyncOptions`, а
    /// `positionEncoding` - любой строкой; по умолчанию это UTF-16.
    #[test]
    fn ranges_are_taken_only_with_a_known_position_encoding() {
        use serde_json::{Value, json};
        let capabilities = |sync: Value, encoding: Value| {
            let capabilities = json!({"textDocumentSync": sync, "positionEncoding": encoding});

            incremental(&serde_json::from_value(capabilities).unwrap())
        };
        assert_eq!(
            capabilities(json!(2), Value::Null),
            Some(PositionEncoding::Utf16)
        );
        assert_eq!(
            capabilities(json!({"openClose": true, "change": 2}), json!("utf-8")),
            Some(PositionEncoding::Utf8)
        );
        assert_eq!(
            capabilities(json!(2), json!("utf-32")),
            Some(PositionEncoding::Utf32)
        );
        assert_eq!(capabilities(json!({"change": 1}), Value::Null), None);
        assert_eq!(capabilities(json!({"openClose": true}), Value::Null), None);
        assert_eq!(capabilities(json!(0), Value::Null), None);
        assert_eq!(capabilities(json!(2), json!("utf-7")), None);
        assert_eq!(capabilities(Value::Null, Value::Null), None);
    }
}
