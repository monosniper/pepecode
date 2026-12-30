//! Свёрнутые строки: свёртка и разворачивание, высокие строки, перевод строк файла в ряды экрана и
//! обратно.

use super::{Editor, Fold, shifted_fold};
use crate::buffer::TextPosition;

impl Editor {
    /// Свёртки по порядку строк.
    pub fn folds(&self) -> &[Fold] {
        &self.folds
    }

    /// Число рядов на экране: строки файла без скрытых, а также ряды продолжения перенесённых строк
    /// и лишние ряды высоких.
    pub fn rows(&self) -> usize {
        self.rows_before(self.buffer.line_count())
    }

    /// Первый ряд экрана строки файла `line`. У скрытой строки это ряд той, под которой она
    /// свёрнута.
    pub fn row_of(&self, line: usize) -> usize {
        let index = self.folds.partition_point(|fold| fold.head < line);
        match index.checked_sub(1).map(|index| self.folds[index]) {
            Some(fold) if line <= fold.last => self.rows_before(fold.head),
            _ => self.rows_before(line),
        }
    }

    /// Скрыта ли строка `line` под другой.
    pub(super) fn is_hidden(&self, line: usize) -> bool {
        let index = self.folds.partition_point(|fold| fold.head < line);

        index
            .checked_sub(1)
            .is_some_and(|index| line <= self.folds[index].last)
    }

    /// Число рядов экрана до строки `line`, которая не скрыта свёрткой или идёт за концом файла.
    fn rows_before(&self, line: usize) -> usize {
        let wraps = &self.wraps;
        let folds_above = self.folds.iter().take_while(|fold| fold.head < line);

        let own_rows = line + wraps.extra_before(line) + self.gaps.rows_above(line);

        folds_above.fold(own_rows, |row, fold| {
            let hidden_gaps = self.gaps.rows_above(fold.last) - self.gaps.rows_above(fold.head);
            let hidden_lines = fold.last - fold.head + hidden_gaps;
            let hidden_extra_rows =
                wraps.extra_before(fold.last + 1) - wraps.extra_before(fold.head + 1);
            let row = row - hidden_lines - hidden_extra_rows;
            match fold.rows > 1 {
                // Высокая строка занимает свои ряды вместо рядов переноса.
                true => row - wraps.breaks(fold.head).len() + fold.rows - 1,
                false => row,
            }
        })
    }

    /// Сколько рядов экрана занимает строка `line`.
    pub fn rows_of(&self, line: usize) -> usize {
        (self.folds.binary_search_by_key(&line, |fold| fold.head))
            .ok()
            .filter(|&index| self.folds[index].rows > 1)
            .map_or_else(
                || self.breaks(line).len() + 1,
                |index| self.folds[index].rows,
            )
    }

    /// Свёрнуто ли под строкой `line` высокой свёрткой. Её ряды не связаны с переносом.
    pub fn is_tall(&self, line: usize) -> bool {
        (self.folds.binary_search_by_key(&line, |fold| fold.head))
            .is_ok_and(|index| self.folds[index].rows > 1)
    }

    /// Строка файла, которая стоит на экране в ряду `row`; у пустого ряда это строка над ним, а у
    /// первого в файле - под ним.
    pub fn line_at(&self, row: usize) -> usize {
        // Ищется последняя строка, первый ряд которой не ниже `row`: первые ряды строк не убывают.
        let (mut line, mut end) = (0, self.buffer.line_count());
        while end - line > 1 {
            let middle = (line + end) / 2;
            match self.row_of(middle) <= row {
                true => line = middle,
                false => end = middle,
            }
        }
        let index = self.folds.partition_point(|fold| fold.head < line);
        match index.checked_sub(1).map(|index| self.folds[index]) {
            Some(fold) if line <= fold.last => fold.head,
            _ => line,
        }
    }

    /// Ближайшая строка ниже `line`, которая не скрыта свёрткой.
    pub(super) fn visible_line_below(&self, line: usize) -> Option<usize> {
        let fold = self.folds.binary_search_by_key(&line, |fold| fold.head);
        let last = fold.map_or(line, |index| self.folds[index].last);

        Some(last + 1).filter(|&next| next < self.buffer.line_count())
    }

    /// Ближайшая строка выше `line`, которая не скрыта свёрткой.
    pub(super) fn visible_line_above(&self, line: usize) -> Option<usize> {
        let previous = line.checked_sub(1)?;
        let index = self.folds.partition_point(|fold| fold.head < previous);
        let fold = index.checked_sub(1).map(|index| self.folds[index]);

        Some(match fold {
            Some(fold) if previous <= fold.last => fold.head,
            _ => previous,
        })
    }

    /// Сворачивает строки после `head` по `last`, а если в `head` уже что-то свёрнуто,
    /// разворачивает. Возвращает, изменились ли свёртки.
    pub(super) fn fold(&mut self, head: usize, last: usize) -> bool {
        let old_count = self.folds.len();
        self.folds.retain(|fold| fold.head != head);
        if self.folds.len() != old_count {
            return true;
        }

        self.hide(head, last, 1)
    }

    /// Сворачивает строки после `head` по `last`; строка `head` занимает `rows` рядов. У той же
    /// свёртки меняет только число рядов. Возвращает, изменились ли свёртки.
    pub(super) fn fold_tall(&mut self, head: usize, last: usize, rows: usize) -> bool {
        let rows = rows.max(1);
        if let Some(fold) =
            (self.folds.iter_mut()).find(|fold| (fold.head, fold.last) == (head, last))
        {
            return std::mem::replace(&mut fold.rows, rows) != rows;
        }
        self.folds.retain(|fold| fold.head != head);

        self.hide(head, last, rows)
    }

    /// Ведёт свёртки за правками, сделанными с номера текста `old_revision`: те, что ниже правки,
    /// сдвигаются, а задетые правкой или курсорами разворачиваются. `caret_blocks` - прежние строки
    /// курсоров и выделений по порядку, а `None` - команда правит не у курсоров; `old_line_count` -
    /// прежнее число строк.
    pub(super) fn shift_folds(
        &mut self,
        caret_blocks: Option<&[(usize, usize)]>,
        old_revision: u64,
        old_line_count: usize,
    ) {
        let Some(changes) = self.buffer.changes_since(old_revision) else {
            // Правок больше, чем помнит буфер: они считаются одной, от первого курсора до последнего,
            // а сделанные не у курсоров могли задеть любую свёртку.
            let Some(caret_blocks) = caret_blocks else {
                return self.folds.clear();
            };
            let first = (caret_blocks.iter().chain(&self.caret_blocks()))
                .map(|block| block.0)
                .min();
            let last = caret_blocks.iter().map(|block| block.1).max();
            let (first, last) = (first.unwrap_or(0), last.unwrap_or(usize::MAX));
            let offset = self.buffer.line_count() as isize - old_line_count as isize;
            self.folds.retain_mut(|fold| {
                let is_below = fold.head > last;
                if is_below {
                    fold.shift(offset);
                }

                is_below || fold.last < first
            });
            return;
        };
        let changes: Vec<_> = changes.collect();
        let caret_blocks = caret_blocks.unwrap_or_default();
        self.folds.retain_mut(|fold| {
            let block = caret_blocks.partition_point(|block| block.1 < fold.head);
            if (caret_blocks.get(block)).is_some_and(|block| block.0 <= fold.last) {
                return false;
            }

            let lines = shifted_fold((fold.head, fold.last), changes.iter().copied());
            if let Some(lines) = lines {
                (fold.head, fold.last) = lines;
            }

            lines.is_some()
        });
    }

    /// Прячет строки после `head` по `last`; строка `head` занимает `rows` рядов.
    fn hide(&mut self, head: usize, last: usize, rows: usize) -> bool {
        let last = last.min(self.buffer.line_count() - 1);
        if head < last {
            // Новая свёртка убирает те, с которыми пересекается.
            self.folds
                .retain(|fold| fold.last < head || fold.head > last);
            let index = self.folds.partition_point(|fold| fold.head < head);
            self.folds.insert(index, Fold { head, last, rows });
            // Курсор со скрытой строки переходит в конец строки `head`: она остаётся видна.
            let is_hidden = |position: TextPosition| head < position.line && position.line <= last;
            (self.other_carets)
                .retain(|caret| !is_hidden(caret.position) && !is_hidden(caret.anchor));
            if is_hidden(self.caret_position) || is_hidden(self.anchor) {
                let end = TextPosition {
                    line: head,
                    column: self.len(head),
                };
                (self.caret_position, self.anchor, self.goal_column) = (end, end, end.column);
            }

            return true;
        }

        false
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{move_caret, place};
    use super::super::{CaretRange, Command, Motion};
    use super::*;
    use crate::buffer::tests::buffer;

    #[test]
    fn folded_lines_are_skipped_and_unfold_under_the_cursor() {
        let mut editor = Editor::new(buffer("fold", "0\n1\n2\n3\n4\n5\n6"));
        editor.apply(Command::Fold(1, 3));
        editor.apply(Command::Fold(4, 5));

        assert_eq!(editor.rows(), 4);
        assert_eq!(editor.folds(), [(1, 3), (4, 5)]);
        assert_eq!([0, 1, 2, 3].map(|row| editor.line_at(row)), [0, 1, 4, 6]);
        assert_eq!(
            [0, 1, 2, 3, 4, 5, 6].map(|line| editor.row_of(line)),
            [0, 1, 1, 1, 2, 2, 3]
        );
        place(&mut editor, 1, 0, false);
        assert_eq!(move_caret(&mut editor, Motion::Lines(1)), (4, 0));
        assert_eq!(move_caret(&mut editor, Motion::Lines(1)), (6, 0));
        // Правка выше сдвигает свёртку, а курсор, поставленный на скрытую строку, разворачивает её.
        place(&mut editor, 0, 0, false);
        editor.apply(Command::NewLine);
        assert_eq!(editor.folds(), [(2, 4), (5, 6)]);
        place(&mut editor, 3, 0, false);
        assert_eq!(editor.folds(), [(5, 6)]);
        assert!(editor.apply(Command::Fold(5, 6)));
        assert_eq!((editor.folds().len(), editor.rows()), (0, 8));
        // Сворачивать одну строку нечего, и видимое не меняется.
        assert!(!editor.apply(Command::Fold(7, 7)));
    }

    /// Свёртка над экраном не двигает видимое, а та, что накрыла верх, оставляет свою строку.
    #[test]
    fn folding_above_keeps_the_top_of_the_screen() {
        let mut editor = Editor::new(buffer("fold-top", "а\n".repeat(100)));
        editor.apply(Command::Scroll(50.5));
        editor.apply(Command::Fold(10, 29));
        assert_eq!((editor.top(), editor.line_at(31)), (31.5, 50));
        let rows = 1;
        editor.apply(Command::FoldTall {
            head: 40,
            last: 99,
            rows,
        });
        assert_eq!((editor.top(), editor.line_at(21)), (21.0, 40));
        editor.apply(Command::Fold(10, 29));
        assert_eq!((editor.top(), editor.line_at(40)), (40.0, 40));
    }

    #[test]
    fn tall_fold_is_one_step_for_the_cursor_and_several_rows_on_screen() {
        let mut editor = Editor::new(buffer("tall", "0\n1\n2\n3\n4\n5"));
        let tall_fold = |rows| Command::FoldTall {
            head: 1,
            last: 3,
            rows,
        };
        assert!(editor.apply(tall_fold(4)));
        // Строка 1 занимает ряды 1-4, строки 2 и 3 скрыты.
        assert_eq!(editor.rows(), 7);
        assert_eq!(
            [0, 1, 2, 3, 4, 5, 6].map(|row| editor.line_at(row)),
            [0, 1, 1, 1, 1, 4, 5]
        );
        assert_eq!(
            [0, 1, 2, 4, 5].map(|line| editor.row_of(line)),
            [0, 1, 1, 5, 6]
        );
        assert_eq!(editor.rows_of(1), 4);
        // Курсор проходит высокую строку за шаг в обе стороны.
        assert_eq!(move_caret(&mut editor, Motion::Lines(1)), (1, 0));
        assert_eq!(move_caret(&mut editor, Motion::Lines(1)), (4, 0));
        assert_eq!(move_caret(&mut editor, Motion::Lines(-1)), (1, 0));
        // Та же высокая свёртка меняет высоту, а не разворачивается. Обычная свёртка её снимает.
        assert!(editor.apply(tall_fold(2)));
        assert!(!editor.apply(tall_fold(2)));
        assert_eq!((editor.rows(), editor.folds()[0].rows), (5, 2));
        assert!(editor.apply(Command::Fold(1, 3)));
        assert!(editor.folds().is_empty());
        // Правка в видимой строке и переход на скрытую разворачивают высокую строку.
        editor.apply(tall_fold(3));
        place(&mut editor, 1, 0, false);
        editor.apply(Command::Type("x".into()));
        assert!(editor.folds().is_empty());
        editor.apply(tall_fold(3));
        place(&mut editor, 2, 0, false);
        assert!(editor.folds().is_empty());
    }

    #[test]
    fn folds_between_edited_lines_stay_folded() {
        let text: String = (0..40).map(|line| format!("{line}\n")).collect();
        let folded = |name, lines: &[usize]| {
            let mut editor = Editor::new(buffer(name, &text));
            for (head, last) in [(5, 6), (20, 25), (33, 34)] {
                editor.apply(Command::Fold(head, last));
            }
            let carets = lines.iter().map(|&line| {
                let position = TextPosition { line, column: 0 };

                CaretRange {
                    anchor: position,
                    position,
                }
            });
            editor.apply(Command::SetCarets(carets.collect()));

            editor
        };
        let mut editor = folded("fold-between", &[10, 30]);
        editor.apply(Command::Type("x".into()));
        assert_eq!(editor.folds(), [(5, 6), (20, 25), (33, 34)]);
        // Каждую свёртку сдвигают только правки выше неё.
        editor.apply(Command::NewLine);
        assert_eq!(editor.folds(), [(5, 6), (21, 26), (35, 36)]);
        editor.apply(Command::CutLine);
        assert_eq!(editor.folds(), [(5, 6), (20, 25), (33, 34)]);
        // Вырезанная строка прямо над свёрткой и вставка над ней свёртку не задевают.
        let mut editor = folded("fold-above", &[4, 19]);
        editor.apply(Command::CutLine);
        assert_eq!(editor.folds(), [(4, 5), (18, 23), (31, 32)]);
        // Курсор в строке свёртки разворачивает только её.
        let mut editor = folded("fold-touched", &[10, 20]);
        editor.apply(Command::Type("x".into()));
        assert_eq!(editor.folds(), [(5, 6), (33, 34)]);
        // Стёртый перевод строки присоединяет строку к последней скрытой.
        let mut editor = folded("fold-joined", &[7, 30]);
        editor.apply(Command::Delete(Motion::Left));
        assert_eq!(editor.folds(), [(19, 24), (31, 32)]);
    }

    /// Правок бывает больше, чем помнит буфер.
    #[test]
    fn folds_outside_the_edited_lines_survive_any_number_of_edits() {
        let mut editor = Editor::new(buffer("fold-many", "x\n".repeat(6000)));
        for (head, last) in [(2, 3), (1000, 1001), (5500, 5501)] {
            editor.apply(Command::Fold(head, last));
        }
        place(&mut editor, 10, 0, false);
        place(&mut editor, 5000, 1, true);
        editor.apply(Command::Indent);
        assert_eq!(editor.folds(), [(2, 3), (5500, 5501)]);
        // Где правит отмена, курсоры не говорят, а правок буфер всех не помнит.
        editor.apply(Command::Undo);
        assert!(editor.folds().is_empty());
    }

    /// Замены могут стоять где угодно: разворачиваются только задетые свёртки.
    #[test]
    fn replacement_unfolds_only_what_it_touches() {
        let text: String = (0..40).map(|line| format!("{line}\n")).collect();
        let mut editor = Editor::new(buffer("fold-replace", &text));
        for (head, last) in [(5, 6), (20, 25), (33, 34)] {
            editor.apply(Command::Fold(head, last));
        }
        let at = |line| TextPosition { line, column: 0 };
        let edits = vec![
            (at(22), at(22), "x".to_owned()),
            (at(10), at(10), "a\nb\n".to_owned()),
        ];
        editor.apply(Command::Replace(edits));
        assert_eq!(editor.folds(), [(5, 6), (35, 36)]);
        editor.apply(Command::Undo);
        assert_eq!(editor.folds(), [(5, 6), (33, 34)]);
    }

    #[test]
    fn folds_follow_deleted_lines_and_unfold_when_edited() {
        let mut editor = Editor::new(buffer("fold-edit", "0\n1\n2\n3\n4\n5\n6\n7"));
        editor.apply(Command::Fold(3, 4));
        editor.apply(Command::Fold(6, 7));
        // Удалённая строка выше сдвигает свёртку вверх.
        place(&mut editor, 1, 0, false);
        place(&mut editor, 2, 0, true);
        editor.apply(Command::Delete(Motion::Left));
        assert_eq!(editor.folds(), [(2, 3), (5, 6)]);
        // Правка в первой строке свёртки разворачивает её, остальные остаются.
        place(&mut editor, 2, 0, false);
        editor.apply(Command::Type("x".into()));
        assert_eq!(editor.folds(), [(5, 6)]);
        // Отмена и возврат тоже задевают только свёртку на месте правки.
        editor.apply(Command::Fold(2, 3));
        editor.apply(Command::Undo);
        assert_eq!(editor.folds(), [(5, 6)]);
        editor.apply(Command::Undo);
        assert_eq!(editor.folds(), [(6, 7)], "строка вернулась выше свёртки");
        editor.apply(Command::Redo);
        assert_eq!(editor.folds(), [(5, 6)]);
    }
}
