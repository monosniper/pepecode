//! Готовит правку текста для языкового сервера: диапазоном в единицах сервера, если он такие правки
//! принимает.

use lsp_types::{
    Position, PositionEncodingKind, Range, ServerCapabilities, TextDocumentContentChangeEvent,
    TextDocumentSyncCapability, TextDocumentSyncKind,
};
use pepe_core::{EditPoint, Snapshot, TextChange};

/// Если с прошлой отправки накопилось больше правок, серверу уходит весь текст.
const MAX_SYNC_CHANGES: usize = 256;
/// Если вставлено больше байт, серверу тоже уходит весь текст.
const MAX_SYNC_INSERTED: usize = 64 << 10;

/// Принимает ли сервер с возможностями `capabilities` правки диапазонами (`textDocumentSync.change`
/// = 2). Позиции редактор считает в единицах UTF-16; сервер, который выбрал другие, протокол
/// нарушает, и ему уходит весь текст.
pub fn accepts_ranges(capabilities: &ServerCapabilities) -> bool {
    let change = match &capabilities.text_document_sync {
        Some(TextDocumentSyncCapability::Kind(kind)) => Some(*kind),
        Some(TextDocumentSyncCapability::Options(options)) => options.change,
        None => None,
    };
    let is_utf16 = (capabilities.position_encoding.as_ref())
        .is_none_or(|encoding| *encoding == PositionEncodingKind::UTF16);

    is_utf16 && change == Some(TextDocumentSyncKind::INCREMENTAL)
}

fn position(point: EditPoint) -> Position {
    Position::new(point.line as u32, point.utf16 as u32)
}

/// Правка для `didChange` одним диапазоном: от ревизии `sent_revision`, которую
/// сервер уже получил, до снимка `text`. `combined_change` объединяет все правки между ними в одну,
/// если их не больше заданного числа. `None` - нужно слать весь текст: сервер не принимает
/// диапазоны (`accepts_ranges`), правки неизвестны (текст перечитан с диска) или их слишком много.
pub fn range_change(
    accepts_ranges: bool,
    sent_revision: u64,
    text: &Snapshot,
    combined_change: impl FnOnce(u64, usize) -> Option<TextChange>,
) -> Option<TextDocumentContentChangeEvent> {
    if !accepts_ranges {
        return None;
    }
    let change = combined_change(sent_revision, MAX_SYNC_CHANGES)?;
    let inserted_text = text.between(change.start, change.new_end);
    if inserted_text.len() > MAX_SYNC_INSERTED {
        return None;
    }
    let range = Range::new(position(change.start), position(change.old_end));

    Some(TextDocumentContentChangeEvent {
        range: Some(range),
        range_length: None,
        text: inserted_text,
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

    /// Текст `text` после правки `change` с позициями в единицах UTF-16.
    fn applied(text: &str, change: &TextDocumentContentChangeEvent) -> String {
        let offset = |position: Position| {
            let line = position.line as usize;
            let mut units_left = position.character as usize;
            let start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
            let mut end_index = start;
            for char in text[start..].chars() {
                if units_left == 0 {
                    break;
                }
                units_left -= char.len_utf16();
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
            let change =
                range_change(true, sent_revision, &snapshot, of(Some(buffer), &snapshot)).unwrap();
            assert_eq!(applied(old, &change), snapshot.text(), "{count}");
        }
    }

    #[test]
    fn whole_text_goes_when_in_doubt() {
        let dir = crate::infra::util::TempDir::new("sync-doubt");
        let path = dir.join("a.txt");
        std::fs::write(&path, "а\n").unwrap();
        let mut editor = Editor::new(Buffer::open(&path).unwrap());
        let sent_revision = editor.buffer().revision();
        let old_snapshot = editor.buffer().snapshot();
        editor.apply(Command::Type("б".into()));
        let buffer = editor.buffer();
        let new_snapshot = buffer.snapshot();
        assert!(
            range_change(
                true,
                sent_revision,
                &new_snapshot,
                of(Some(buffer), &new_snapshot)
            )
            .is_some()
        );
        assert_eq!(
            range_change(
                false,
                sent_revision,
                &new_snapshot,
                of(Some(buffer), &new_snapshot)
            ),
            None
        );
        assert_eq!(
            range_change(true, sent_revision, &new_snapshot, of(None, &new_snapshot)),
            None
        );
        assert_eq!(
            range_change(
                true,
                sent_revision,
                &old_snapshot,
                of(Some(buffer), &old_snapshot)
            ),
            None
        );
        // Текст, перечитанный с диска, прежних правок не помнит.
        let reread = Buffer::open(&path).unwrap();
        assert_eq!(
            range_change(
                true,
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
                true,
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
    fn ranges_are_taken_only_in_utf16() {
        use serde_json::{Value, json};
        let accepts = |sync: Value, encoding: Value| {
            let capabilities = json!({"textDocumentSync": sync, "positionEncoding": encoding});

            accepts_ranges(&serde_json::from_value(capabilities).unwrap())
        };
        assert!(accepts(json!(2), Value::Null));
        assert!(accepts(
            json!({"openClose": true, "change": 2}),
            json!("utf-16")
        ));
        for encoding in ["utf-8", "utf-32", "utf-7"] {
            assert!(!accepts(json!(2), json!(encoding)), "{encoding}");
        }
        for sync in [
            json!({"change": 1}),
            json!({"openClose": true}),
            json!(0),
            Value::Null,
        ] {
            assert!(!accepts(sync.clone(), Value::Null), "{sync}");
        }
    }
}
