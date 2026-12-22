//! Ссылки под указателем с Ctrl: адрес в тексте.

use pepe_core::TextPosition;

/// Ссылка в тексте `text` на месте `position`: границы в символах строки и адрес.
pub fn link_at(
    text: &pepe_core::Snapshot,
    position: TextPosition,
) -> Option<((usize, usize), String)> {
    let text = text.line(position.line);
    let (start, end) = crate::infra::url::url_at(&text, position.column)?;
    let address = text.chars().skip(start).take(end - start).collect();

    Some(((start, end), address))
}
