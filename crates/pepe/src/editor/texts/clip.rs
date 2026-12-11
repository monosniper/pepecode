//! Обмен показанного текста с буфером обмена `Board` (C33): копия, вырезание после записи,
//! вставка в то же место.

use std::path::PathBuf;

use pepe_core::{Command, Cursor, Editor};

use super::Texts;
use super::msg::{Exchange, On, ScrollAfter};
use crate::app::ask::Ticket;
use crate::app::{Answer, Cx, Fx};
use crate::chrome::notice::msg::NoticeMsg;
use crate::editor::board::{
    Board,
    msg::{BoardAnswer, BoardMsg},
};
use crate::text::{Text, t};

/// Вопрос `Board`: копия; вырезание выделения или строк курсоров (`lines`) текста `path` номера
/// `revision`; вставка в место `Spot`.
#[derive(Debug)]
pub(super) enum Clip {
    Copy,
    Cut {
        path: PathBuf,
        revision: u64,
        lines: bool,
    },
    Paste(Spot),
}

/// Место показанного текста, в которое легла бы вставка: путь, состояние, курсор, выделение.
#[derive(Debug, PartialEq)]
pub(super) struct Spot {
    path: PathBuf,
    state: u64,
    caret: Cursor,
    selection: Option<(Cursor, Cursor)>,
}

impl Spot {
    fn of(editor: &Editor) -> Self {
        Spot {
            path: editor.buffer().path().to_owned(),
            state: editor.state(),
            caret: editor.cursor(),
            selection: editor.selection(),
        }
    }
}

impl Texts {
    /// Ctrl+C, Ctrl+X, Ctrl+V показанного текста (C33): копия и вырезание - выделения, без него -
    /// строк курсоров (копия строки при одном курсоре выделяет её сразу), вырезание - после
    /// ответа `Copied`; вставка - чтением буфера в нынешнее место.
    pub(super) fn exchange(&mut self, exchange: Exchange, cx: &mut Cx, fx: &mut Fx<Self>) {
        let Some(editor) = self.shown() else {
            return;
        };
        let refusal = match exchange {
            Exchange::Cut => Text::CutNotEditable,
            _ => Text::PasteNotEditable,
        };
        if exchange != Exchange::Copy && !self.editable() {
            return fx.to(NoticeMsg::Show(t(refusal).into()));
        }
        let (spot, revision) = (Spot::of(editor), editor.buffer().revision());
        let (text, lines) = match editor.has_selection() {
            true => (editor.selected_text().unwrap_or_default(), false),
            false => (editor.line_text(), true),
        };
        let lone = lines && exchange == Exchange::Copy && editor.caret_count() == 1;
        let line = lone.then(|| editor.cursor().line);
        let (ticket, asker) = fx.ask::<Board>();
        let clip = match exchange {
            Exchange::Paste => Clip::Paste(spot),
            Exchange::Cut => Clip::Cut {
                path: spot.path,
                revision,
                lines,
            },
            Exchange::Copy => Clip::Copy,
        };
        self.asked.wait(ticket, clip);
        if exchange == Exchange::Paste {
            return fx.to(BoardMsg::Paste { asker });
        }
        fx.to(BoardMsg::Copy { text, lines, asker });
        if let Some(line) = line {
            self.select_line(line, cx, fx);
        }
    }

    /// Строка `line` показанного текста выделяется целиком.
    fn select_line(&mut self, line: usize, cx: &mut Cx, fx: &mut Fx<Self>) {
        let Some(editor) = self.shown() else {
            return;
        };
        let end = Cursor {
            line,
            column: editor.buffer().line_len(line),
        };
        for (cursor, select) in [(Cursor { line, column: 0 }, false), (end, true)] {
            let place = Command::Place { cursor, select };
            self.edit(On::Shown, place, ScrollAfter::Stay, cx, fx);
        }
    }

    /// Ответ `Board`: отказ - "буфер занят", ничего не вырезано и не вставлено; записано -
    /// вырезание того же номера текста; прочитано - вставка, если место то же (строки,
    /// скопированные без выделения, - целыми строками над курсором без выделения).
    pub(super) fn answered(
        &mut self,
        ticket: Ticket,
        answer: Answer,
        cx: &mut Cx,
        fx: &mut Fx<Self>,
    ) {
        let Answer::Board(answer) = answer else {
            return;
        };
        let Some(clip) = self.asked.take(ticket) else {
            return;
        };
        match (*answer, clip) {
            (BoardAnswer::Refused, _) => fx.to(NoticeMsg::Show(t(Text::ClipboardBusy).into())),
            (
                BoardAnswer::Copied,
                Clip::Cut {
                    path,
                    revision,
                    lines,
                },
            ) => {
                let command = match lines {
                    true => Command::CutLine,
                    false => Command::Insert(String::new()),
                };
                let on = On::At { path, revision };
                self.edit(on, command, ScrollAfter::Reveal, cx, fx);
            }
            (
                BoardAnswer::Pasted {
                    text: Some(text),
                    line,
                },
                Clip::Paste(spot),
            ) => {
                let here = self.shown().map(Spot::of);
                if here.as_ref() != Some(&spot) || !self.editable() {
                    return fx.to(NoticeMsg::Show(t(Text::PasteDropped).into()));
                }
                let command = match (spot.selection, line) {
                    (None, true) => Command::InsertLine(text),
                    _ => Command::Insert(text),
                };
                self.edit(On::Shown, command, ScrollAfter::Reveal, cx, fx);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use pepe_core::Command;

    use crate::app::harness::{Harness, Part, Scene, scenario};
    use crate::editor::Texts;
    use crate::editor::board::Board;
    use crate::editor::texts::msg::{On, ScrollAfter, TextsMsg};
    use crate::text::{Text, t};

    /// Поток чтения буфера в трассе.
    const READ: &str = "чтение буфера";

    fn text(h: &Harness) -> String {
        let editor = h.view::<Texts>().iter().next().expect("текст открыт");

        editor.buffer().snapshot().text()
    }

    /// Команда показанному тексту, как от клавиши.
    fn apply(h: &mut Harness, command: Command) {
        let (on, scroll) = (On::Shown, ScrollAfter::Stay);
        h.send(
            Part::Keymap,
            TextsMsg::Apply {
                on,
                command,
                scroll,
            },
        );
    }

    fn paste(h: &mut Harness) {
        h.key("Ctrl+V");
        h.run(Part::Board, READ);
    }

    #[test]
    fn lines_of_every_caret_are_cut_and_pasted_back_one_per_caret() {
        let at = |line| pepe_core::Cursor { line, column: 0 };
        let steps = |h: &mut Harness| {
            apply(h, Command::Carets(vec![(at(0), at(0)), (at(2), at(2))]));
            h.key("Ctrl+X");
            assert_eq!(text(h), "2\n4");
            paste(h);
        };
        let scene = |s: Scene| s.project(&[("lines.txt", "1\n2\n3\n4")]).open("lines.txt");
        let h = scenario!(Texts, scene: scene, steps: steps);
        assert_eq!(text(&h), "1\n2\n3\n4");
    }

    #[test]
    fn paste_after_an_edit_is_dropped() {
        let steps = |h: &mut Harness| {
            paste(h);
            assert_eq!(text(h), "Pabc");
            h.key("Ctrl+V");
            apply(h, Command::Type("x".into()));
            h.run(Part::Board, READ);
        };
        let scene = |s: Scene| {
            (s.project(&[("paste.txt", "abc")]))
                .open("paste.txt")
                .clipboard("P")
        };
        let h = scenario!(Texts, scene: scene, steps: steps);
        assert_eq!(text(&h), "Pxabc");
        let notice = h.view::<crate::chrome::notice::Notice>().text();
        assert_eq!(notice, Some(t(Text::PasteDropped)));
    }

    #[test]
    fn cut_line_is_pasted_above_and_copied_line_stays_selected() {
        let steps = |h: &mut Harness| {
            h.key("Ctrl+X");
            assert_eq!(text(h), "два\n");
            paste(h);
            assert_eq!(text(h), "раз\nдва\n");
            let cursor = pepe_core::Cursor { line: 0, column: 1 };
            let select = false;
            apply(h, Command::Place { cursor, select });
            h.key("Ctrl+C");
            let editor = h.view::<Texts>().iter().next().expect("текст открыт");
            assert_eq!(editor.selected_text().as_deref(), Some("раз"));
            h.key("Down");
            paste(h);
        };
        let scene = |s: Scene| s.project(&[("line.txt", "раз\nдва\n")]).open("line.txt");
        let h = scenario!(Texts, scene: scene, steps: steps);
        assert_eq!(text(&h), "раз\nраз\nдва\n");
    }

    #[test]
    fn busy_clipboard_neither_copies_nor_cuts() {
        let steps = |h: &mut Harness| {
            h.key("Ctrl+V");
            h.key("Ctrl+A");
            h.key("Ctrl+X");
        };
        let scene = |s: Scene| {
            (s.project(&[("busy.txt", "abc")]))
                .open("busy.txt")
                .clipboard("P")
        };
        let h = scenario!(Texts, scene: scene, steps: steps);
        assert_eq!(text(&h), "abc");
        assert_eq!(h.view::<Board>().text(), Some("P"));
        let notice = h.view::<crate::chrome::notice::Notice>().text();
        assert_eq!(notice, Some(t(Text::ClipboardBusy)));
    }
}
