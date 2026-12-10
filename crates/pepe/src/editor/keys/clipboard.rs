//! Обмен с буфером обмена: Ctrl+C, Ctrl+X, Ctrl+V, копирование строки и ответ на вставку.

use pepe_core::{Command, Editor};

use crate::text::{Phrase, Text, t};
use crate::{
    app::{App, PasteTarget, Place},
    editor::commands::ScrollAfter,
};

pub(crate) const CLIPBOARD_BUSY: &str = t(Text::ClipboardBusy);

pub(super) const PASTE_DROPPED: &str = t(Text::PasteDropped);

impl App {
    /// Ctrl+C, Ctrl+X и Ctrl+V.
    pub(crate) fn exchange(&mut self, letter: char) {
        let (Some(clipboard), Some(editor)) = (&self.clipboard, self.tabs.shown()) else {
            return;
        };
        match exchange(letter, self.pasting.is_some(), editor.has_selection()) {
            Exchange::Paste if !self.editable() => {
                self.show_notice(t(Text::PasteNotEditable).into());
            }
            Exchange::Paste => {
                self.pasting = Some(PasteTarget::Editor(place(editor)));
                clipboard.paste();
            }
            Exchange::Copy { cut: true } if !self.editable() => {
                self.show_notice(t(Text::CutNotEditable).into());
            }
            Exchange::Copy { cut } => {
                if let Some(text) = editor.selected_text() {
                    clipboard.copy(text);
                    self.line_copy = None;
                }
                // Курсоры без выделения ничего не стирают.
                if cut {
                    self.apply_silently(Command::Insert(String::new()), ScrollAfter::Reveal);
                }
            }
            Exchange::Line { cut: true } if !self.editable() => {
                self.show_notice(t(Text::CutNotEditable).into());
            }
            Exchange::Line { cut } => {
                let text = editor.line_text();
                clipboard.copy(text.clone());
                self.copy_line(text, cut);
            }
            Exchange::Busy => self.show_notice(CLIPBOARD_BUSY.into()),
        }
    }

    /// Строки курсоров `text` уже в буфере обмена: они помечаются строчной копией и при `cut`
    /// удаляются, иначе строка единственного курсора выделяется.
    pub(super) fn copy_line(&mut self, text: String, cut: bool) {
        self.line_copy = Some(text);
        match (cut, self.tabs.shown()) {
            (true, _) => self.apply_silently(Command::CutLine, ScrollAfter::Reveal),
            (false, Some(editor)) if editor.caret_count() == 1 => {
                self.select_line(editor.cursor().line)
            }
            (false, Some(_)) => {}
            (false, None) => {}
        }
    }

    /// Ответ на запрос вставки. Текст вставляется, только если с момента запроса не изменились
    /// ни текст, ни курсор, ни выделение: иначе он лёг бы не туда, куда его просили.
    pub(crate) fn pasted(&mut self, pasted: Result<Option<String>, String>) {
        let asked = match self.pasting.take() {
            // Вставку просила строка ввода: в неё идёт первая строка текста, если она ещё
            // открыта.
            Some(PasteTarget::Prompt(id)) => {
                if let (Some(prompt), Ok(Some(text))) = (self.find.prompt_mut(), &pasted)
                    && prompt.id == id
                {
                    prompt
                        .typing()
                        .insert(text.lines().next().unwrap_or_default().trim());
                    self.refresh();
                }
                return;
            }
            Some(PasteTarget::Editor(place)) => place,
            // Ответ, которого никто не ждёт.
            None => return,
        };
        let now = self.tabs.shown().map(place);
        match pasted {
            // Пока клавиши у панели файлов или строки ввода, текст не правится: вставка легла бы
            // вслепую, а найденные вхождения устарели бы.
            Ok(Some(text))
                if Some(&asked) == now.as_ref()
                    && !self.files.browsing()
                    && !self.find.typing() =>
            {
                let command = match asked.3 {
                    None if self.line_copy.as_ref() == Some(&text) => Command::InsertLine(text),
                    _ => Command::Insert(text),
                };
                self.apply_silently(command, ScrollAfter::Reveal);
            }
            Ok(Some(_)) => self.show_notice(PASTE_DROPPED.into()),
            Ok(None) => {}
            Err(error) => self.fail(Phrase::Clipboard(&error).to_string()),
        }
    }
}

/// Место, в которое вставка легла бы сейчас.
pub(super) fn place(editor: &Editor) -> Place {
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
    use crate::app::tests::{text, with_tab};
    use pepe_core::Motion;

    #[test]
    fn lines_of_every_caret_are_cut_and_pasted_back_one_per_caret() {
        let (mut app, _events) = with_tab("lines.txt", "1\n2\n3\n4");
        let at = |line| pepe_core::Cursor { line, column: 0 };
        app.apply_silently(
            Command::Carets(vec![(at(0), at(0)), (at(2), at(2))]),
            ScrollAfter::Stay,
        );
        app.copy_line(app.tabs.list[0].line_text(), true);
        assert_eq!(text(&app), "2\n4");
        app.pasting = Some(PasteTarget::Editor(place(&app.tabs.list[0])));
        app.pasted(Ok(Some("1\n3\n".into())));
        assert_eq!(text(&app), "1\n2\n3\n4");
    }

    #[test]
    fn paste_after_edit_is_dropped() {
        let (mut app, _events) = with_tab("paste.txt", "abc");
        app.pasting = Some(PasteTarget::Editor(place(&app.tabs.list[0])));
        app.pasted(Ok(Some("P".into())));
        assert_eq!(text(&app), "Pabc");
        app.pasting = Some(PasteTarget::Editor(place(&app.tabs.list[0])));
        app.apply_silently(Command::Type("x".into()), ScrollAfter::Reveal);
        app.pasted(Ok(Some("Q".into())));
        assert_eq!(text(&app), "Pxabc");
        assert_eq!(app.notice.as_deref(), Some(PASTE_DROPPED));
    }

    #[test]
    fn line_cut_is_pasted_above_only_as_the_same_text() {
        let (mut app, _events) = with_tab("line.txt", "раз\nдва\n");
        app.copy_line(app.tabs.list[0].line_text(), true);
        assert_eq!(text(&app), "два\n");
        app.pasting = Some(PasteTarget::Editor(place(&app.tabs.list[0])));
        app.pasted(Ok(Some("раз\n".into())));
        assert_eq!(text(&app), "раз\nдва\n");
        // Другой текст и вставка вместо выделения ложатся на место курсора.
        app.pasting = Some(PasteTarget::Editor(place(&app.tabs.list[0])));
        app.pasted(Ok(Some("x".into())));
        assert_eq!(text(&app), "раз\nxдва\n");
        app.apply_silently(Command::SelectAll, ScrollAfter::Reveal);
        app.pasting = Some(PasteTarget::Editor(place(&app.tabs.list[0])));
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
        app.copy_line(app.tabs.list[0].line_text(), false);
        assert_eq!(text(&app), "раз\nдва\n");
        assert_eq!(app.tabs.list[0].selected_text().as_deref(), Some("раз"));
        app.apply_silently(
            Command::Move {
                motion: Motion::Lines(1),
                select: false,
            },
            ScrollAfter::Reveal,
        );
        app.pasting = Some(PasteTarget::Editor(place(&app.tabs.list[0])));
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
