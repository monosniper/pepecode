//! Ссылки под указателем с Ctrl: адрес в тексте.

use pepe_core::Cursor;

/// Ссылка в тексте `text` на месте `cursor`: границы в символах строки и адрес.
pub fn link_at(text: &pepe_core::Snapshot, cursor: Cursor) -> Option<((usize, usize), String)> {
    let text = text.line(cursor.line);
    let (start, end) = crate::infra::url::url_at(&text, cursor.column)?;
    let address = text.chars().skip(start).take(end - start).collect();

    Some(((start, end), address))
}
