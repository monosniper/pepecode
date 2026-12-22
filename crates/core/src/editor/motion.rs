//! Движение курсора и выделение: цель движения, постановка курсора, слово под курсором, сдвиг области.

use super::{Editor, Motion};
use crate::{
    buffer::TextPosition,
    cells,
    word::{CharKind, count, word_step_len},
};

impl Editor {
    pub(super) fn scroll(&mut self, lines: f64) -> bool {
        if !lines.is_finite() {
            return false;
        }
        let last = self.rows() - 1;
        let top = (self.top + lines).max(0.0).min(last as f64);

        std::mem::replace(&mut self.top, top) != top
    }

    pub(super) fn scroll_sideways(&mut self, columns: f64) -> bool {
        if !columns.is_finite() || self.wraps.width > 0 {
            return false;
        }
        let left = (self.left + columns).max(0.0);

        std::mem::replace(&mut self.left, left) != left
    }

    /// Выделяет слово, символы или пробелы, в которые входит символ справа от места `caret_position`
    /// (в конце строки - слева).
    pub(super) fn select_word(&mut self, position: TextPosition) -> bool {
        let TextPosition { line, column } = self.clamp(position);
        let content = self.buffer.content(line);
        let kind = content
            .chars_at(column)
            .next()
            .or_else(|| content.chars_at(column).reversed().next())
            .map(CharKind::of);
        let run = |chars| kind.map_or(0, |kind| count(&mut Iterator::peekable(chars), kind));
        let start = column - run(content.chars_at(column).reversed());
        let end = column + run(content.chars_at(column));

        self.select(
            TextPosition {
                line,
                column: start,
            },
            TextPosition { line, column: end },
        )
    }

    /// Выделяет текст от `start` до `end`, курсор в `end`. Возвращает, изменилось ли что-то.
    pub(super) fn select(&mut self, start: TextPosition, end: TextPosition) -> bool {
        self.goal_column = end.column;

        (
            std::mem::replace(&mut self.caret_position, end),
            std::mem::replace(&mut self.anchor, start),
        ) != (end, start)
    }

    /// Ставит курсор; без `select` якорь переезжает к нему. Возвращает, изменилось ли что-то.
    pub(super) fn put(&mut self, position: TextPosition, select: bool, keep_goal: bool) -> bool {
        if !keep_goal {
            self.goal_column = position.column;
        }
        let anchor = if select { self.anchor } else { position };

        (
            std::mem::replace(&mut self.caret_position, position),
            std::mem::replace(&mut self.anchor, anchor),
        ) != (position, anchor)
    }

    /// Место, в которое `motion` приводит курсор.
    pub(super) fn target(&self, motion: Motion, select: bool) -> TextPosition {
        let last = self.buffer.line_count() - 1;
        let TextPosition { line, column } = self.caret_position;
        let (line, column) = match (motion, self.selection()) {
            // Без Shift стрелка снимает выделение и встаёт на его край.
            (Motion::Left, Some((start, _))) if !select => return start,
            (Motion::Right, Some((_, end))) if !select => return end,
            (Motion::Left | Motion::WordLeft, _) if column == 0 && line > 0 => {
                (line - 1, self.len(line - 1))
            }
            (Motion::Right | Motion::WordRight, _) if column == self.len(line) && line < last => {
                (line + 1, 0)
            }
            // Шаг - графема: курсор не встаёт внутрь эмодзи или символа с ударением.
            (Motion::Left, _) => (
                line,
                self.grapheme_boundary(line, column.saturating_sub(1), false),
            ),
            (Motion::Right, _) => (line, self.grapheme_boundary(line, column + 1, true)),
            (Motion::WordLeft, _) => {
                let before = self.buffer.content(line).chars_at(column).reversed();

                (
                    line,
                    self.grapheme_boundary(line, column - word_step_len(before), false),
                )
            }
            (Motion::WordRight, _) => {
                let after = self.buffer.content(line).chars_at(column);

                (
                    line,
                    self.grapheme_boundary(line, column + word_step_len(after), true),
                )
            }
            (Motion::Lines(lines), _) => {
                // Шаг идёт по рядам экрана: свёрнутое курсор перешагивает, высокую строку
                // проходит за один шаг, по рядам перенесённой строки идёт ряд за рядом.
                let from = match lines > 0 && self.is_tall(line) {
                    true => self.row_of(line) + self.rows_of(line) - 1,
                    false => self.row_at(self.caret_position),
                };
                let row = from.saturating_add_signed(lines).min(self.rows() - 1);
                let line = self.line_at(row);

                (
                    line,
                    self.column_in_piece(line, row - self.row_of(line), self.goal_column),
                )
            }
            (Motion::LineStart, _) => (line, self.row_edge(self.caret_position, false)),
            (Motion::LineEnd, _) => (line, self.row_edge(self.caret_position, true)),
            (Motion::FileStart, _) => (0, 0),
            (Motion::FileEnd, _) => (last, self.len(last)),
        };

        TextPosition { line, column }
    }

    /// Граница графем строки `line` у символа `column` (`cells::boundary`): сам он, если он на
    /// границе, иначе начало его графемы (`forward` - конец).
    pub(super) fn grapheme_boundary(&self, line: usize, column: usize, forward: bool) -> usize {
        // Ограничение: графемы ищутся в окне вокруг места; в цепочке флагов длиннее окна граница
        // может сдвинуться на символ.
        const WINDOW: usize = 64;
        let len = self.len(line);
        let column = column.min(len);
        let from = column.saturating_sub(WINDOW);
        let text = self.buffer.line(line, from..(column + WINDOW).min(len));

        from + cells::boundary(&text, column - from, forward)
    }

    /// Место `caret_position` внутри файла и не внутри графемы.
    pub(super) fn clamp_position(&self, position: TextPosition) -> TextPosition {
        let TextPosition { line, column } = self.clamp(position);

        TextPosition {
            line,
            column: self.grapheme_boundary(line, column, false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Command;
    use super::super::tests::{moved, text};
    use super::*;
    use crate::buffer::tests::buffer;

    #[test]
    fn cursor_steps_by_characters_and_wraps_between_lines() {
        let mut editor = Editor::new(buffer("steps", "да\r\n🙂ok"));

        assert_eq!(moved(&mut editor, Motion::Right), (0, 1));
        assert_eq!(moved(&mut editor, Motion::Right), (0, 2));
        assert_eq!(moved(&mut editor, Motion::Right), (1, 0));
        assert_eq!(moved(&mut editor, Motion::Right), (1, 1));
        assert_eq!(moved(&mut editor, Motion::LineEnd), (1, 3));
        assert!(!editor.apply(Command::Move {
            motion: Motion::Right,
            select: false
        }));
        assert_eq!(moved(&mut editor, Motion::LineStart), (1, 0));
        assert_eq!(moved(&mut editor, Motion::Left), (0, 2));
        assert_eq!(moved(&mut editor, Motion::LineStart), (0, 0));
        assert!(!editor.apply(Command::Move {
            motion: Motion::Left,
            select: false
        }));
    }

    #[test]
    fn cursor_keeps_its_column_across_shorter_lines() {
        let mut editor = Editor::new(buffer("goal", "длинная строка\nкор\nещё длинная"));
        editor.apply(Command::SetCaret {
            caret_position: TextPosition {
                line: 0,
                column: 10,
            },
            select: false,
        });

        assert_eq!(moved(&mut editor, Motion::Lines(1)), (1, 3));
        assert_eq!(moved(&mut editor, Motion::Lines(1)), (2, 10));
        assert_eq!(moved(&mut editor, Motion::Lines(10)), (2, 10));
        assert_eq!(moved(&mut editor, Motion::Lines(-10)), (0, 10));
    }

    #[test]
    fn horizontal_move_resets_the_kept_column() {
        let mut editor = Editor::new(buffer("reset", "длинная строка\nкор\nещё длинная"));
        editor.apply(Command::SetCaret {
            caret_position: TextPosition {
                line: 0,
                column: 10,
            },
            select: false,
        });
        editor.apply(Command::Move {
            motion: Motion::Lines(1),
            select: false,
        });
        editor.apply(Command::Move {
            motion: Motion::Left,
            select: false,
        });

        assert_eq!(moved(&mut editor, Motion::Lines(1)), (2, 2));
    }

    #[test]
    fn cursor_stays_put_in_an_empty_file_and_at_extreme_distances() {
        let mut editor = Editor::new(buffer("void", ""));
        for motion in [
            Motion::Left,
            Motion::Right,
            Motion::LineEnd,
            Motion::Lines(1),
        ] {
            assert!(!editor.apply(Command::Move {
                motion,
                select: false,
            }));
        }
        let mut editor = Editor::new(buffer("extreme", "а\nб\nв"));

        assert_eq!(moved(&mut editor, Motion::Lines(isize::MAX)), (2, 0));
        assert_eq!(moved(&mut editor, Motion::Lines(isize::MIN)), (0, 0));
    }

    fn selecting(editor: &mut Editor, motion: Motion) -> Option<((usize, usize), (usize, usize))> {
        editor.apply(Command::Move {
            motion,
            select: true,
        });

        editor
            .selection()
            .map(|(start, end)| ((start.line, start.column), (end.line, end.column)))
    }

    #[test]
    fn cursor_jumps_over_words_and_to_the_file_edges() {
        let mut editor = Editor::new(buffer("words", "  привет_мир, foo(x)\nвторая"));

        assert_eq!(moved(&mut editor, Motion::WordRight), (0, 12));
        assert_eq!(moved(&mut editor, Motion::WordRight), (0, 13));
        assert_eq!(moved(&mut editor, Motion::WordRight), (0, 17));
        assert_eq!(moved(&mut editor, Motion::WordRight), (0, 18));
        assert_eq!(moved(&mut editor, Motion::WordLeft), (0, 17));
        assert_eq!(moved(&mut editor, Motion::WordLeft), (0, 14));
        assert_eq!(moved(&mut editor, Motion::LineEnd), (0, 20));
        assert_eq!(moved(&mut editor, Motion::WordRight), (1, 0));
        assert_eq!(moved(&mut editor, Motion::WordLeft), (0, 20));
        assert_eq!(moved(&mut editor, Motion::FileEnd), (1, 6));
        assert_eq!(moved(&mut editor, Motion::FileStart), (0, 0));
        assert_eq!(moved(&mut editor, Motion::WordLeft), (0, 0));
    }

    #[test]
    fn word_jump_stops_at_the_line_start_and_crosses_blank_runs() {
        let mut editor = Editor::new(buffer("jump", "первая\n  два2 \tтри\n   "));
        editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 1, column: 4 },
            select: false,
        });

        assert_eq!(moved(&mut editor, Motion::WordLeft), (1, 2));
        assert_eq!(moved(&mut editor, Motion::WordLeft), (1, 0));
        assert_eq!(moved(&mut editor, Motion::WordRight), (1, 6));
        assert_eq!(moved(&mut editor, Motion::WordRight), (1, 11));
        assert_eq!(
            selecting(&mut editor, Motion::WordLeft),
            Some(((1, 8), (1, 11)))
        );
        assert_eq!(moved(&mut editor, Motion::FileEnd), (2, 3));
        assert_eq!(moved(&mut editor, Motion::WordLeft), (2, 0));
        assert_eq!(moved(&mut editor, Motion::WordRight), (2, 3));
    }

    #[test]
    fn selection_follows_the_cursor_and_collapses_to_its_edge() {
        let mut editor = Editor::new(buffer("select", "раз два\nтри"));
        editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 0, column: 4 },
            select: false,
        });

        assert_eq!(editor.selection(), None);
        assert_eq!(
            selecting(&mut editor, Motion::Lines(1)),
            Some(((0, 4), (1, 3)))
        );
        assert_eq!(
            selecting(&mut editor, Motion::FileStart),
            Some(((0, 0), (0, 4)))
        );
        assert_eq!(
            selecting(&mut editor, Motion::Right),
            Some(((0, 1), (0, 4)))
        );
        assert_eq!(moved(&mut editor, Motion::Right), (0, 4));
        assert_eq!(editor.selection(), None);
        selecting(&mut editor, Motion::WordLeft);
        assert_eq!(moved(&mut editor, Motion::Left), (0, 0));
        assert!(editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 1, column: 1 },
            select: true,
        }));
        assert_eq!(editor.selection().map(|(start, _)| start.column), Some(0));
        assert!(editor.apply(Command::Move {
            motion: Motion::Lines(0),
            select: false,
        }));
        assert_eq!(editor.selection(), None);
    }

    #[test]
    fn placed_cursor_stays_inside_the_file() {
        let mut editor = Editor::new(buffer("place", "раз\nдва"));

        assert!(editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 9, column: 9 },
            select: false
        }));
        assert_eq!(editor.caret_position(), TextPosition { line: 1, column: 3 });
        assert!(!editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 1, column: 3 },
            select: false
        }));
    }

    #[test]
    fn word_and_whole_text_are_selected() {
        let mut editor = Editor::new(buffer("select-word", "foo(привет_мир)  бар\nвторая"));
        let mut word = |column| {
            editor.apply(Command::SelectWord(TextPosition { line: 0, column }));

            editor
                .selection()
                .map(|(start, end)| (start.column, end.column))
        };

        assert_eq!(word(1), Some((0, 3)));
        assert_eq!(word(3), Some((3, 4)));
        assert_eq!(word(8), Some((4, 14)));
        assert_eq!(word(15), Some((15, 17)));
        assert_eq!(word(99), Some((17, 20)));
        assert!(!editor.apply(Command::SelectWord(TextPosition {
            line: 0,
            column: 99
        })));
        assert!(editor.apply(Command::SelectAll));
        assert!(!editor.apply(Command::SelectAll));
        assert_eq!(
            editor.selection(),
            Some((
                TextPosition { line: 0, column: 0 },
                TextPosition { line: 1, column: 6 }
            ))
        );
        assert!(editor.apply(Command::Delete(Motion::Left)));
        assert_eq!(text(&editor), "");
        assert_eq!(editor.buffer().line_count(), 1);
    }

    #[test]
    fn nothing_is_selected_in_an_empty_file() {
        let mut editor = Editor::new(buffer("empty-select", ""));

        assert!(!editor.apply(Command::SelectAll));
        assert!(!editor.apply(Command::SelectWord(TextPosition { line: 0, column: 0 })));
        assert_eq!(editor.selection(), None);
    }

    #[test]
    fn cursor_steps_over_whole_graphemes_and_keeps_its_cell_across_lines() {
        // Ячейки строки 0: "a" 0, "👍🏽" 1-2, "b" 3, "漢" 4-5.
        let mut editor = Editor::new(buffer("graphemes", "a👍\u{1f3fd}b漢\ne\u{301}x\nabcdefg"));

        assert_eq!(moved(&mut editor, Motion::Right), (0, 1));
        assert_eq!(moved(&mut editor, Motion::Right), (0, 3));
        assert_eq!(moved(&mut editor, Motion::Right), (0, 4));
        assert_eq!(moved(&mut editor, Motion::Right), (0, 5));
        assert_eq!(editor.cell_column(editor.caret_position()), 6);
        assert_eq!(moved(&mut editor, Motion::Left), (0, 4));
        assert_eq!(moved(&mut editor, Motion::Left), (0, 3));
        assert_eq!(moved(&mut editor, Motion::Left), (0, 1));
        // Место внутри графемы - её начало.
        editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 0, column: 2 },
            select: false,
        });
        assert_eq!(editor.caret_position(), TextPosition { line: 0, column: 1 });
        editor.apply(Command::Move {
            motion: Motion::Right,
            select: false,
        });
        // Ячейка 3: в строке "éx" из двух ячеек - её конец, ниже - снова ячейка 3.
        assert_eq!(moved(&mut editor, Motion::Lines(1)), (1, 3));
        assert_eq!(moved(&mut editor, Motion::Lines(1)), (2, 3));
        editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 2, column: 5 },
            select: false,
        });
        // Ячейка 5 - вторая половина "漢": курсор встаёт перед ним.
        assert_eq!(moved(&mut editor, Motion::Lines(-2)), (0, 4));
    }

    #[test]
    fn backspace_and_delete_remove_a_whole_grapheme() {
        let mut editor = Editor::new(buffer("erase", "a👍\u{1f3fd}b\ne\u{301}x"));
        editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 0, column: 3 },
            select: false,
        });

        assert!(editor.apply(Command::Delete(Motion::Left)));
        assert_eq!(text(&editor), "ab\ne\u{301}x");
        assert_eq!(editor.caret_position(), TextPosition { line: 0, column: 1 });
        editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 1, column: 0 },
            select: false,
        });
        assert!(editor.apply(Command::Delete(Motion::Right)));
        assert_eq!(text(&editor), "ab\nx");
    }
}
