//! Обмен с буфером обмена: Ctrl+C, Ctrl+X, Ctrl+V, копирование строки и ответ на вставку.

use pepe_core::Editor;

use crate::app::Place;
use crate::text::{Text, t};

pub(crate) const CLIPBOARD_BUSY: &str = t(Text::ClipboardBusy);

pub(crate) const PASTE_DROPPED: &str = t(Text::PasteDropped);

/// Место, в которое вставка легла бы сейчас.
pub(crate) fn place(editor: &Editor) -> Place {
    (
        editor.buffer().path().to_owned(),
        editor.state(),
        editor.cursor(),
        editor.selection(),
    )
}

/// Что делать по Ctrl+C, Ctrl+X или Ctrl+V.
#[derive(Debug, PartialEq)]
pub(crate) enum Exchange {
    Paste,
    /// Скопировать выделение; `cut` - затем удалить его.
    Copy {
        cut: bool,
    },
    /// Скопировать строку курсора целиком, `cut` - затем удалить её: выделения нет.
    Line {
        cut: bool,
    },
    /// Сообщить, что буфер обмена занят.
    Busy,
}

/// Пока на запрос вставки нет ответа (`busy`), поток буфера обмена занят: копирование встало бы
/// в очередь за ним, и вырезание удалило бы текст, не скопировав его.
pub(crate) fn exchange(letter: char, busy: bool, selected: bool) -> Exchange {
    match (letter, busy, selected) {
        ('v', false, _) => Exchange::Paste,
        (_, true, _) => Exchange::Busy,
        (_, false, true) => Exchange::Copy { cut: letter == 'x' },
        (_, false, false) => Exchange::Line { cut: letter == 'x' },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::PasteTarget;
    use crate::app::tests::{text, with_tab};
    use crate::editor::commands::ScrollAfter;
    use pepe_core::Command;
    use pepe_core::Motion;

    #[test]
    fn lines_of_every_caret_are_cut_and_pasted_back_one_per_caret() {
        let (mut app, _events) = with_tab("lines.txt", "1\n2\n3\n4");
        let at = |line| pepe_core::Cursor { line, column: 0 };
        app.apply_silently(
            Command::Carets(vec![(at(0), at(0)), (at(2), at(2))]),
            ScrollAfter::Stay,
        );
        app.copy_line(crate::app::tests::tab(&app, 0).line_text(), true);
        assert_eq!(text(&app), "2\n4");
        app.parts.board.wait_paste(PasteTarget::Editor(place(
            &app.parts.texts[&app.parts.panes[0]],
        )));
        app.pasted(Ok(Some("1\n3\n".into())));
        assert_eq!(text(&app), "1\n2\n3\n4");
    }

    #[test]
    fn paste_after_edit_is_dropped() {
        let (mut app, _events) = with_tab("paste.txt", "abc");
        app.parts.board.wait_paste(PasteTarget::Editor(place(
            &app.parts.texts[&app.parts.panes[0]],
        )));
        app.pasted(Ok(Some("P".into())));
        assert_eq!(text(&app), "Pabc");
        app.parts.board.wait_paste(PasteTarget::Editor(place(
            &app.parts.texts[&app.parts.panes[0]],
        )));
        app.apply_silently(Command::Type("x".into()), ScrollAfter::Reveal);
        app.pasted(Ok(Some("Q".into())));
        assert_eq!(text(&app), "Pxabc");
        assert_eq!(app.parts.notice.text(), Some(PASTE_DROPPED));
    }

    #[test]
    fn line_cut_is_pasted_above_only_as_the_same_text() {
        let (mut app, _events) = with_tab("line.txt", "раз\nдва\n");
        app.copy_line(crate::app::tests::tab(&app, 0).line_text(), true);
        assert_eq!(text(&app), "два\n");
        app.parts.board.wait_paste(PasteTarget::Editor(place(
            &app.parts.texts[&app.parts.panes[0]],
        )));
        app.pasted(Ok(Some("раз\n".into())));
        assert_eq!(text(&app), "раз\nдва\n");
        // Другой текст и вставка вместо выделения ложатся на место курсора.
        app.parts.board.wait_paste(PasteTarget::Editor(place(
            &app.parts.texts[&app.parts.panes[0]],
        )));
        app.pasted(Ok(Some("x".into())));
        assert_eq!(text(&app), "раз\nxдва\n");
        app.apply_silently(Command::SelectAll, ScrollAfter::Reveal);
        app.parts.board.wait_paste(PasteTarget::Editor(place(
            &app.parts.texts[&app.parts.panes[0]],
        )));
        app.pasted(Ok(Some("раз\n".into())));
        assert_eq!(text(&app), "раз\n");
    }

    #[test]
    fn copied_line_stays_selected_and_is_pasted_above() {
        let (mut app, _events) = with_tab("line.txt", "раз\nдва\n");
        app.apply_silently(
            Command::Place {
                cursor: pepe_core::Cursor { line: 0, column: 1 },
                select: false,
            },
            ScrollAfter::Reveal,
        );
        app.copy_line(crate::app::tests::tab(&app, 0).line_text(), false);
        assert_eq!(text(&app), "раз\nдва\n");
        assert_eq!(
            crate::app::tests::tab(&app, 0).selected_text().as_deref(),
            Some("раз")
        );
        app.apply_silently(
            Command::Move {
                motion: Motion::Lines(1),
                select: false,
            },
            ScrollAfter::Reveal,
        );
        app.parts.board.wait_paste(PasteTarget::Editor(place(
            &app.parts.texts[&app.parts.panes[0]],
        )));
        app.pasted(Ok(Some("раз\n".into())));
        assert_eq!(text(&app), "раз\nраз\nдва\n");
    }

    #[test]
    fn busy_clipboard_neither_copies_nor_cuts() {
        assert_eq!(exchange('v', false, false), Exchange::Paste);
        assert_eq!(exchange('v', false, true), Exchange::Paste);
        assert_eq!(exchange('c', false, true), Exchange::Copy { cut: false });
        assert_eq!(exchange('x', false, true), Exchange::Copy { cut: true });
        assert_eq!(exchange('x', false, false), Exchange::Line { cut: true });
        assert_eq!(exchange('c', false, false), Exchange::Line { cut: false });
        assert_eq!(exchange('x', true, false), Exchange::Busy);
        assert_eq!(exchange('x', true, true), Exchange::Busy);
        assert_eq!(exchange('c', true, true), Exchange::Busy);
        assert_eq!(exchange('v', true, false), Exchange::Busy);
        assert_eq!(exchange('c', true, false), Exchange::Busy);
    }
}
