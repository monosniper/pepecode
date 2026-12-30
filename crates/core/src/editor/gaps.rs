//! Пустые ряды между строками: в них рисуют то, чего в тексте нет. Курсор такие ряды перешагивает.

use super::Editor;

/// `rows` пустых рядов перед строкой `next_line`; после последней строки она равна их числу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    pub next_line: usize,
    pub rows: usize,
}

/// Промежутки по порядку строк.
#[derive(Default)]
pub(super) struct Gaps {
    list: Vec<Gap>,
    /// Число рядов до каждого промежутка, последним - число всех.
    rows_before: Vec<usize>,
}

impl Gaps {
    fn set(&mut self, list: Vec<Gap>) {
        let mut row_count = 0;
        self.rows_before.clear();
        self.rows_before.push(0);
        for gap in &list {
            row_count += gap.rows;
            self.rows_before.push(row_count);
        }
        self.list = list;
    }

    /// Число пустых рядов над строкой `line`.
    pub(super) fn rows_above(&self, line: usize) -> usize {
        let index = self.list.partition_point(|gap| gap.next_line <= line);

        self.rows_before.get(index).copied().unwrap_or(0)
    }
}

impl Editor {
    /// Сколько строк в прежнем тексте, чьи номера стоят слева от своих.
    pub fn old_line_count(&self) -> Option<usize> {
        self.old_line_count
    }

    pub fn gaps(&self) -> &[Gap] {
        &self.gaps.list
    }

    /// Промежутки перед строками с `first` по `last` и сразу после неё.
    pub fn gaps_between(&self, first: usize, last: usize) -> &[Gap] {
        let start = self.gaps().partition_point(|gap| gap.next_line < first);
        let end = self.gaps().partition_point(|gap| gap.next_line <= last + 1);

        &self.gaps()[start..end]
    }

    /// Ряд, с которого начинается промежуток перед строкой `next_line`.
    pub fn gap_row(&self, next_line: usize) -> usize {
        let index = self
            .gaps()
            .binary_search_by_key(&next_line, |gap| gap.next_line);
        let rows = index.map_or(0, |index| self.gaps()[index].rows);

        self.row_of(next_line) - rows
    }

    /// Промежутки, которые поставит команда с `gaps`: непустые, внутри текста и по порядку строк.
    pub fn valid_gaps(&self, mut gaps: Vec<Gap>) -> Vec<Gap> {
        let line_count = self.buffer.line_count();
        gaps.retain(|gap| gap.rows > 0 && gap.next_line <= line_count);
        gaps.sort_by_key(|gap| gap.next_line);
        gaps.dedup_by_key(|gap| gap.next_line);

        gaps
    }

    /// Ставит промежутки `gaps`; верх области просмотра остаётся на том же месте текста.
    /// Возвращает, изменились ли они.
    pub(super) fn set_gaps(&mut self, gaps: Vec<Gap>) -> bool {
        let gaps = self.valid_gaps(gaps);
        if gaps == self.gaps.list {
            return false;
        }
        self.keep_top(|editor| editor.gaps.set(gaps));

        true
    }

    /// Ведёт промежутки за правками, сделанными с номера текста `old_revision`.
    pub(super) fn shift_gaps(&mut self, old_revision: u64) {
        if self.gaps.list.is_empty() || old_revision == self.buffer.revision() {
            return;
        }
        let mut gaps = std::mem::take(&mut self.gaps.list);
        match self.buffer.changes_since(old_revision) {
            Some(changes) => {
                for change in changes {
                    let (start, old_end, new_end) =
                        (change.start.line, change.old_end.line, change.new_end.line);
                    for gap in &mut gaps {
                        if gap.next_line > old_end {
                            gap.next_line = gap.next_line - old_end + new_end;
                        } else if gap.next_line > start {
                            gap.next_line = start + 1;
                        }
                    }
                }
            }
            None => gaps.clear(),
        }
        let line_count = self.buffer.line_count();
        gaps.retain(|gap| gap.next_line <= line_count);
        gaps.dedup_by_key(|gap| gap.next_line);
        self.gaps.set(gaps);
    }

    /// Ближайший к `row` ряд с текстом: ниже него при `downward`, а если там текста нет - выше.
    pub(super) fn text_row(&self, row: usize, downward: bool) -> usize {
        let line = self.line_at(row);
        let (first, last) = (
            self.row_of(line),
            self.row_of(line) + self.rows_of(line) - 1,
        );
        if (first..=last).contains(&row) {
            return row;
        }
        if row < first {
            return first;
        }
        let next_line = self.first_line_below(line);
        match next_line.filter(|_| downward) {
            Some(next_line) => self.row_of(next_line),
            None => last,
        }
    }

    /// Следующая после `line` строка, не скрытая свёрткой.
    fn first_line_below(&self, line: usize) -> Option<usize> {
        let fold = self.folds.iter().find(|fold| fold.head == line);
        let next_line = fold.map_or(line, |fold| fold.last) + 1;

        (next_line < self.buffer.line_count()).then_some(next_line)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{move_caret, place};
    use super::super::{Command, Motion};
    use super::*;
    use crate::buffer::tests::buffer;

    fn gap(next_line: usize, rows: usize) -> Gap {
        Gap { next_line, rows }
    }

    fn with_gaps(name: &str, gaps: &[Gap]) -> Editor {
        let mut editor = Editor::new(buffer(name, "0\n1\n2\n3\n4"));
        assert!(editor.apply(Command::Gaps(gaps.to_vec())));

        editor
    }

    #[test]
    fn gaps_push_the_lines_below_them_apart() {
        let mut editor = with_gaps("gaps", &[gap(2, 3), gap(0, 1), gap(5, 2)]);
        assert_eq!(editor.rows(), 11);
        assert_eq!(
            [0, 1, 2, 3, 4].map(|line| editor.row_of(line)),
            [1, 2, 6, 7, 8]
        );
        assert_eq!(
            [0, 2, 5].map(|next_line| editor.gap_row(next_line)),
            [0, 3, 9]
        );
        assert_eq!(
            [0, 1, 2, 3, 5, 6, 10].map(|row| editor.line_at(row)),
            [0, 0, 1, 1, 1, 2, 4]
        );
        assert!(!editor.apply(Command::Gaps(vec![gap(0, 1), gap(2, 3), gap(5, 2)])));
        assert!(editor.apply(Command::Gaps(Vec::new())));
        assert_eq!(editor.rows(), 5);
    }

    #[test]
    fn caret_steps_over_the_gaps() {
        let mut editor = with_gaps("gaps-caret", &[gap(0, 1), gap(2, 3), gap(5, 2)]);
        place(&mut editor, 1, 0, false);
        assert_eq!(move_caret(&mut editor, Motion::Lines(1)), (2, 0));
        assert_eq!(move_caret(&mut editor, Motion::Lines(-1)), (1, 0));
        assert_eq!(move_caret(&mut editor, Motion::Lines(-5)), (0, 0));
        assert_eq!(move_caret(&mut editor, Motion::Lines(50)), (4, 0));
    }

    #[test]
    fn gaps_follow_the_edits_and_hide_in_folds() {
        let mut editor = with_gaps("gaps-edits", &[gap(2, 3)]);
        place(&mut editor, 0, 0, false);
        editor.apply(Command::NewLine);
        assert_eq!(editor.gaps(), [gap(3, 3)]);
        // Перевод строки в конце строки над промежутком: он остаётся над прежней строкой.
        place(&mut editor, 2, 1, false);
        editor.apply(Command::NewLine);
        assert_eq!(editor.gaps(), [gap(4, 3)]);
        assert_eq!(editor.rows(), 10);
        editor.apply(Command::Fold(2, 5));
        assert_eq!((editor.rows(), editor.row_of(6)), (4, 3));
        assert_eq!(editor.line_at(3), 6);
    }

    #[test]
    fn view_stays_on_its_text_when_gaps_come_and_go() {
        let mut editor = Editor::new(buffer("gaps-top", "а\n".repeat(100)));
        editor.apply(Command::Scroll(20.5));
        editor.apply(Command::Gaps(vec![gap(5, 4), gap(30, 2)]));
        assert_eq!(editor.top(), 24.5);
        editor.apply(Command::Gaps(Vec::new()));
        assert_eq!(editor.top(), 20.5);
    }

    /// Перечитанный текст остаётся на той же строке, хотя рядов над ней стало другое число.
    #[test]
    fn reload_keeps_the_top_line() {
        let read = || buffer("gaps-reload", "а\n".repeat(40));
        let mut editor = Editor::new(read());
        editor.apply(Command::Gaps(vec![gap(5, 7)]));
        editor.apply(Command::Fold(10, 13));
        let top = editor.row_of(20) as f64 + 0.5;
        editor.apply(Command::Scroll(top));
        assert_eq!(top, 24.5);
        editor.apply(Command::Reload(read()));
        assert_eq!(editor.top(), 20.5);
        editor.apply(Command::Gaps(vec![gap(5, 7)]));
        assert_eq!(editor.top(), 27.5);
    }
}
