//! Подсказки в тексте: подписи между символами строки, которых нет в буфере. Курсор, выделение,
//! копирование и поиск их не видят, но место в ряду они занимают и на перенос строк влияют.

use super::Editor;
use crate::{buffer::TextPosition, cells};

/// Подсказка перед символом `at` с подписью `label`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inlay {
    pub at: TextPosition,
    pub label: Box<str>,
}

/// Размер подписи подсказки относительно шрифта кода.
pub const INLAY_SIZE: f32 = 0.85;
/// Сколько ячеек кода занимают поля плашки подсказки и зазоры вокруг неё.
const INLAY_PADDING: f32 = 1.0;

impl Inlay {
    /// Сколько ячеек ряда занимает подсказка: подпись мельче кода (`INLAY_SIZE`), к ней добавлены
    /// поля и зазоры.
    pub fn cells(&self) -> usize {
        (cells::advance(&self.label, 0, cells::TAB_WIDTH) as f32 * INLAY_SIZE + INLAY_PADDING)
            .ceil() as usize
    }
}

/// Подсказки строки `line` из `inlays`, упорядоченных по месту.
pub(super) fn inlays_on_line(inlays: &[Inlay], line: usize) -> &[Inlay] {
    let start = inlays.partition_point(|inlay| inlay.at.line < line);
    let end = start + inlays[start..].partition_point(|inlay| inlay.at.line == line);

    &inlays[start..end]
}

impl Editor {
    /// Подсказки строки `line` по порядку, кроме стоящих за её концом.
    pub fn inlays(&self, line: usize) -> &[Inlay] {
        let line_inlays = inlays_on_line(&self.inlays, line);
        let len = self.len(line);

        &line_inlays[..line_inlays.partition_point(|inlay| inlay.at.column < len)]
    }

    /// Заменяет подсказки текста на `inlays` и заново переносит строки, у которых они сменились.
    /// Возвращает, сменились ли подсказки. Курсор, у которого сдвинулось начало ряда, стремится к
    /// новой ячейке; у остальных цель прежняя: подсказки приходят и посреди движения по рядам.
    pub(super) fn set_inlays(&mut self, mut inlays: Vec<Inlay>) -> bool {
        inlays.sort_by_key(|inlay| inlay.at);
        if inlays == self.inlays {
            return false;
        }
        let old_inlays = std::mem::replace(&mut self.inlays, inlays);
        let mut changed_lines: Vec<usize> = (old_inlays.iter().chain(&self.inlays))
            .map(|inlay| inlay.at.line)
            .collect();
        changed_lines.sort_unstable();
        changed_lines.dedup();
        changed_lines.retain(|&line| {
            inlays_on_line(&old_inlays, line) != inlays_on_line(&self.inlays, line)
        });
        let positions: Vec<TextPosition> = self.carets().map(|caret| caret.position).collect();
        let old_columns = self.row_columns(&positions);
        self.rewrap_lines(&changed_lines);
        let columns = self.row_columns(&positions);
        let goal_columns = (self.other_carets.iter_mut())
            .map(|caret| &mut caret.goal_column)
            .chain([&mut self.goal_column]);
        for (goal_column, (old, new)) in goal_columns.zip(old_columns.into_iter().zip(columns)) {
            if old != new {
                *goal_column = new;
            }
        }

        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Command, Motion};
    use super::*;
    use crate::buffer::tests::buffer;

    fn inlay(line: usize, column: usize, label: &str) -> Inlay {
        Inlay {
            at: TextPosition { line, column },
            label: label.into(),
        }
    }

    fn wrapped(name: &str, text: &str, width: usize) -> Editor {
        let mut editor = Editor::new(buffer(name, text));
        editor.apply(Command::Wrap(width));

        editor
    }

    #[test]
    fn inlay_takes_cells_of_its_row_and_wraps_with_the_sign_after_it() {
        let mut editor = wrapped("inlay-wrap", "aaaa bbbb cccc\nabcdefghij", 12);
        assert_eq!((editor.breaks(0), editor.rows()), (&[10][..], 3));
        // "xy:" - четыре ячейки: с ней "bbbb" не помещается в первый ряд.
        assert!(editor.apply(Command::Inlays(vec![inlay(0, 5, "xy:")])));
        assert_eq!((editor.breaks(0), editor.rows()), (&[5, 10][..], 4));
        assert!(!editor.apply(Command::Inlays(vec![inlay(0, 5, "xy:")])));
        // Пробела нет, и ряд рвётся перед подсказкой: она уходит в следующий ряд вместе со своим
        // символом.
        editor.apply(Command::Wrap(6));
        assert_eq!(editor.breaks(1), [6]);
        editor.apply(Command::Inlays(vec![inlay(1, 3, "k:")]));
        assert_eq!(editor.breaks(1), [3, 4, 8]);
        assert_eq!(editor.breaks(0), [5, 10]);
        // Подсказки убраны - ряды прежние.
        editor.apply(Command::Inlays(Vec::new()));
        assert_eq!(
            (editor.breaks(0), editor.breaks(1)),
            (&[5, 10][..], &[6][..])
        );
    }

    /// Подсказка сдвинула начало ряда с курсором: стрелка вниз ведёт в ту же ячейку экрана.
    #[test]
    fn arrow_goes_straight_after_an_inlay_moves_the_row() {
        let mut editor = wrapped("inlay-goal", "aaaa bbbb cccc\nabcdefghij", 12);
        let move_down = || Command::Move {
            motion: Motion::Lines(1),
            select: false,
        };
        editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 0, column: 7 },
            select: false,
        });
        editor.apply(Command::ToggleCaret(TextPosition { line: 0, column: 4 }));
        editor.apply(Command::Inlays(vec![inlay(0, 5, "xy:")]));
        // Второй и третий ряд сдвинуты на две ячейки: "bb|bb" и "aaaa|" стоят в четвёртой.
        assert_eq!(editor.breaks(0), [5, 10]);
        editor.apply(move_down());
        let columns: Vec<usize> = editor.carets().map(|caret| caret.position.column).collect();
        assert_eq!(columns, [12, 7]);
    }

    /// Подсказки, пришедшие, пока курсор идёт через короткую строку, его цели не меняют.
    #[test]
    fn inlays_of_other_rows_keep_the_goal_of_the_caret() {
        let mut editor = wrapped("inlay-kept-goal", "abcdefgh\nx\nabcdefgh", 12);
        let move_down = || Command::Move {
            motion: Motion::Lines(1),
            select: false,
        };
        editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 0, column: 6 },
            select: false,
        });
        editor.apply(move_down());
        editor.apply(Command::Inlays(vec![inlay(1, 0, "x:")]));
        editor.apply(move_down());
        assert_eq!(editor.caret_position().column, 6);
    }

    #[test]
    fn wide_signs_of_a_label_take_two_cells() {
        assert_eq!(inlay(0, 0, "漢字").cells(), inlay(0, 0, "abcd").cells());
        assert_eq!(inlay(0, 0, "e\u{301}:").cells(), inlay(0, 0, "e:").cells());
    }

    #[test]
    fn inlays_are_not_text_for_the_cursor() {
        let mut editor = Editor::new(buffer("inlay-cursor", "f(a, b)\nx"));
        editor.apply(Command::Inlays(vec![
            inlay(0, 5, "second:"),
            inlay(0, 2, "first:"),
            inlay(1, 7, "beyond:"),
        ]));
        assert_eq!(editor.inlays(0)[0].at.column, 2, "по порядку мест");
        assert_eq!(editor.inlays(0).len(), 2);
        assert!(
            editor.inlays(1).is_empty(),
            "за концом строки подсказки нет"
        );
        let column_after = |editor: &mut Editor, motion| {
            editor.apply(Command::Move {
                motion,
                select: false,
            });

            editor.caret_position().column
        };
        // Курсор перешагивает подсказку за один шаг по символу.
        assert_eq!(column_after(&mut editor, Motion::Right), 1);
        assert_eq!(column_after(&mut editor, Motion::Right), 2);
        assert_eq!(column_after(&mut editor, Motion::Right), 3);
        assert_eq!(column_after(&mut editor, Motion::Left), 2);
        editor.apply(Command::SelectAll);
        assert_eq!(editor.selected_text().as_deref(), Some("f(a, b)\nx"));
    }
}
