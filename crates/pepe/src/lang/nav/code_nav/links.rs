//! Ссылки под указателем с Ctrl: адрес, путь файла или имя кода, переход по ним.

use pepe_core::Cursor;

/// Ссылка в тексте `editor` на месте `cursor`: границы в символах строки и адрес.
pub(crate) fn link_at(
    editor: &pepe_core::Editor,
    cursor: Cursor,
) -> Option<((usize, usize), String)> {
    let buffer = editor.buffer();
    let text = buffer.line(cursor.line, 0..buffer.line_len(cursor.line));
    let (start, end) = crate::infra::url::url_at(&text, cursor.column)?;
    let address = text.chars().skip(start).take(end - start).collect();

    Some(((start, end), address))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_under_cursor_is_found_for_ctrl_b_and_ctrl_click() {
        let (app, _events) = crate::app::tests::with_tab("a.md", "see https://example.com/x now");
        let at = |column| link_at(crate::app::tests::tab(&app, 0), Cursor { line: 0, column });
        assert_eq!(
            at(8).map(|(_, address)| address).as_deref(),
            Some("https://example.com/x")
        );
        assert!(at(1).is_none());
    }
}
