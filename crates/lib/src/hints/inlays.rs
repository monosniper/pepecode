//! Подсказки в коде из ответа сервера (`textDocument/inlayHint`).

use lsp_types::{InlayHint, InlayHintLabel};
use pepe_core::{Inlay, Snapshot, TextPosition};

/// Подсказка в тексте `text` из ответа сервера `hint`: позиция UTF-16 переводится в символы, части
/// подписи склеиваются.
pub fn inlay(text: &Snapshot, hint: InlayHint) -> Option<Inlay> {
    let (line, utf16_column) = (
        hint.position.line as usize,
        hint.position.character as usize,
    );
    let label: String = match hint.label {
        InlayHintLabel::String(text) => text,
        InlayHintLabel::LabelParts(parts) => parts.into_iter().map(|part| part.value).collect(),
    };
    let label = label.trim();
    if line >= text.line_count() || label.is_empty() || label.contains(char::is_control) {
        return None;
    }

    Some(Inlay {
        at: TextPosition {
            line,
            column: crate::lsp::column(&text.line(line), utf16_column),
        },
        label: label.into(),
    })
}
