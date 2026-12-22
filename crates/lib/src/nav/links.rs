//! Находит в тексте адрес под указателем, чтобы открыть его щелчком с Ctrl.

use pepe_core::TextPosition;

/// Ссылка в тексте `text` на месте `position`: её границы в символах строки и адрес.
pub fn link_at(
    text: &pepe_core::Snapshot,
    position: TextPosition,
) -> Option<((usize, usize), String)> {
    let line = text.line(position.line);
    let (start, end) = crate::infra::url::url_at(&line, position.column)?;
    let address = line.chars().skip(start).take(end - start).collect();

    Some(((start, end), address))
}
