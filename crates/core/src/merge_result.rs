//! Результат слияния, который правят: текст, места кусков в нём и что стало с каждым конфликтом.

use std::ops::Range;

use crate::{
    EditPoint, TextChange, TextPosition,
    diff::{LineChange, Lines, MergeBlock, MergeKind, line_changes, merge, reverted},
};

/// Сторона слияния.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeSide {
    Ours,
    Theirs,
}

/// Кусок слияния и его строки в результате.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultBlock {
    pub block: MergeBlock,
    pub lines: Range<usize>,
}

impl ResultBlock {
    pub fn is_conflict(&self) -> bool {
        self.block.kind == MergeKind::Conflict
    }

    pub fn side(&self, side: MergeSide) -> Range<usize> {
        match side {
            MergeSide::Ours => self.block.ours.clone(),
            MergeSide::Theirs => self.block.theirs.clone(),
        }
    }
}

/// Что стоит на месте конфликта.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictState {
    /// Прежний текст: ничего не выбрано.
    Open,
    Taken(MergeSide),
    /// Набрано руками.
    Edited,
}

/// Сливает версии: изменения без спора уже применены, а на месте конфликтов стоит общий предок.
pub fn merged_text(
    base: &impl Lines,
    ours: &impl Lines,
    theirs: &impl Lines,
) -> (String, Vec<ResultBlock>) {
    let mut lines = Vec::new();
    let mut blocks = Vec::new();
    for block in merge(base, ours, theirs) {
        let start = lines.len();
        match block.kind {
            MergeKind::Unchanged | MergeKind::Ours | MergeKind::Both => {
                lines.extend(block.ours.clone().map(|line| ours.get(line)));
            }
            MergeKind::Theirs => lines.extend(block.theirs.clone().map(|line| theirs.get(line))),
            MergeKind::Conflict => lines.extend(block.base.clone().map(|line| base.get(line))),
        }
        blocks.push(ResultBlock {
            block,
            lines: start..lines.len(),
        });
    }

    (lines.join("\n"), blocks)
}

/// Места кусков `blocks` текста `result_text` в нынешнем тексте `current`, который из него
/// получился.
pub fn placed_blocks(
    blocks: &[ResultBlock],
    result_text: &impl Lines,
    current: &impl Lines,
) -> Vec<ResultBlock> {
    let changes = line_changes(result_text, current);
    // Изменение у границы куска принадлежит куску, который оно задело.
    let shifted_line = |line: usize, is_end: bool| {
        let mut shift = 0;
        for change in &changes {
            let is_before = change.old.end < line || (change.old.end == line && is_end);
            if is_before {
                shift = change.new.end as isize - change.old.end as isize;
            } else if change.old.start < line {
                return if is_end {
                    change.new.end
                } else {
                    change.new.start
                };
            } else {
                break;
            }
        }

        line.saturating_add_signed(shift)
    };

    (blocks.iter())
        .map(|it| {
            let start = shifted_line(it.lines.start, false);

            ResultBlock {
                block: it.block.clone(),
                lines: start..shifted_line(it.lines.end, true).max(start),
            }
        })
        .collect()
}

/// Ведёт места кусков за правкой `edit` текста, в котором до неё было `line_count` строк. Куски идут
/// подряд, поэтому двигаются границы между ними: вставленное на границе достаётся куску после неё, а
/// если там стоит пустой кусок - ему.
pub fn shift_blocks(blocks: &mut [ResultBlock], edit: &TextChange, line_count: usize) {
    let (start, old_end, new_end) = (&edit.start, &edit.old_end, &edit.new_end);
    let is_line_start = |point: &EditPoint| point.chars == 0;
    let shifted_line = |line: usize| line + new_end.line - old_end.line;
    let line_after_edit = |line: usize, is_after_empty: bool| match line {
        // Конец текста.
        _ if line >= line_count => shifted_line(line),
        _ if line < start.line || (line == start.line && !is_line_start(start)) => line,
        _ if line == start.line && !(is_after_empty && is_line_start(new_end)) => line,
        _ if line > old_end.line || (line == old_end.line && is_line_start(old_end)) => {
            shifted_line(line)
        }
        // Граница внутри заменённого: оно целиком достаётся куску перед ней.
        _ => new_end.line + usize::from(!is_line_start(new_end)),
    };
    let mut borders: Vec<usize> = blocks
        .first()
        .map(|block| block.lines.start)
        .into_iter()
        .collect();
    borders.extend(blocks.iter().map(|block| block.lines.end));
    let mut last = 0;
    let new_borders: Vec<usize> = (0..borders.len())
        .map(|index| {
            let line = borders[index];
            let is_after_empty = index > 0 && borders[index - 1] == line;
            let is_before_empty = borders.get(index + 1) == Some(&line);
            let border = match line >= line_count && is_before_empty && !is_after_empty {
                true => line,
                false => line_after_edit(line, is_after_empty),
            };
            last = border.max(last);

            last
        })
        .collect();
    for (block, borders) in blocks.iter_mut().zip(new_borders.windows(2)) {
        block.lines = borders[0]..borders[1];
    }
}

/// Что стоит в результате `current` на месте конфликта `block`.
pub fn conflict_state(
    block: &ResultBlock,
    (base, ours, theirs): (&impl Lines, &impl Lines, &impl Lines),
    current: &impl Lines,
) -> ConflictState {
    let is_same = |range: Range<usize>, get: &dyn Fn(usize) -> bool| {
        range.len() == block.lines.len() && (0..range.len()).all(get)
    };
    let line = |offset: usize| current.get(block.lines.start + offset);
    let (our_lines, their_lines) = (block.block.ours.clone(), block.block.theirs.clone());
    let base_lines = block.block.base.clone();
    if is_same(our_lines.clone(), &|it| {
        line(it) == ours.get(our_lines.start + it)
    }) {
        ConflictState::Taken(MergeSide::Ours)
    } else if is_same(their_lines.clone(), &|it| {
        line(it) == theirs.get(their_lines.start + it)
    }) {
        ConflictState::Taken(MergeSide::Theirs)
    } else if is_same(base_lines.clone(), &|it| {
        line(it) == base.get(base_lines.start + it)
    }) {
        ConflictState::Open
    } else {
        ConflictState::Edited
    }
}

/// Правка результата `current`, которая ставит на место куска строки `range` версии `side`; `None` -
/// менять нечего.
pub fn side_edit(
    block: &ResultBlock,
    (side, range): (&impl Lines, Range<usize>),
    current: &impl Lines,
) -> Option<(TextPosition, TextPosition, String)> {
    let change = LineChange {
        old: range,
        new: block.lines.clone(),
    };

    (!change.old.is_empty() || !change.new.is_empty()).then(|| reverted(&change, side, current))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::{Buffer, Command, Editor, Snapshot};

    fn text(text: &str) -> Snapshot {
        Buffer::decoded(Path::new("a"), text.as_bytes(), None).snapshot()
    }

    const BASE: &str = "1\n2\n3\n4\n5\n6\n";
    const OURS: &str = "1\nдва\n3\n4\n5\n6\nсвоё\n";
    const THEIRS: &str = "ноль\n1\nтва\nтри\n3\n4\n6\n";

    /// Редактор с результатом слияния и слежение за кусками.
    struct Result {
        editor: Editor,
        blocks: Vec<ResultBlock>,
        versions: [Snapshot; 3],
    }

    impl Result {
        fn new(versions: [&str; 3]) -> Self {
            let versions = versions.map(text);
            let (result_text, blocks) = merged_text(&versions[0], &versions[1], &versions[2]);
            let buffer = Buffer::decoded(Path::new("a"), result_text.as_bytes(), None);

            Result {
                editor: Editor::new(buffer),
                blocks,
                versions,
            }
        }

        fn text(&self) -> String {
            self.editor.buffer().snapshot().text()
        }

        fn run(&mut self, command: Command) {
            let (revision, line_count) = (
                self.editor.buffer().revision(),
                self.editor.buffer().line_count(),
            );
            self.editor.apply(command);
            let mut line_count = line_count;
            for change in self.editor.buffer().changes_since(revision).unwrap() {
                shift_blocks(&mut self.blocks, change, line_count);
                line_count = line_count + change.new_end.line - change.old_end.line;
            }
        }

        fn conflict(&self) -> &ResultBlock {
            self.blocks.iter().find(|it| it.is_conflict()).unwrap()
        }

        fn state(&self) -> ConflictState {
            let [base, ours, theirs] = &self.versions;

            conflict_state(self.conflict(), (base, ours, theirs), self.editor.buffer())
        }

        fn take(&mut self, side: MergeSide) {
            let conflict = self.conflict().clone();
            let version = match side {
                MergeSide::Ours => self.versions[1].clone(),
                MergeSide::Theirs => self.versions[2].clone(),
            };
            let range = conflict.side(side);
            let edit = side_edit(&conflict, (&version, range), self.editor.buffer()).unwrap();
            self.run(Command::Replace(vec![edit]));
        }

        /// Куски идут подряд и покрывают весь текст.
        fn check(&self) {
            let mut line = 0;
            for block in &self.blocks {
                assert_eq!(block.lines.start, line, "{:?}", self.blocks);
                line = block.lines.end;
            }
            assert_eq!(line, self.editor.buffer().line_count());
        }
    }

    #[test]
    fn undisputed_changes_are_applied_and_the_conflict_keeps_the_base() {
        let result = Result::new([BASE, OURS, THEIRS]);
        assert_eq!(result.text(), "ноль\n1\n2\n3\n4\n6\nсвоё\n");
        assert_eq!(result.state(), ConflictState::Open);
        assert_eq!(result.conflict().lines, 2..3);
        result.check();
    }

    #[test]
    fn taken_side_replaces_the_conflict_and_undo_opens_it_again() {
        let mut result = Result::new([BASE, OURS, THEIRS]);
        for (side, expected) in [
            (MergeSide::Theirs, "ноль\n1\nтва\nтри\n3\n4\n6\nсвоё\n"),
            (MergeSide::Ours, "ноль\n1\nдва\n3\n4\n6\nсвоё\n"),
        ] {
            result.take(side);
            assert_eq!(result.text(), expected);
            assert_eq!(result.state(), ConflictState::Taken(side));
            result.check();
        }
        result.run(Command::Undo);
        assert_eq!(result.state(), ConflictState::Taken(MergeSide::Theirs));
        result.run(Command::Undo);
        assert_eq!(result.state(), ConflictState::Open);
        result.check();
    }

    #[test]
    fn typing_inside_a_conflict_is_a_solution_and_outside_is_not() {
        let mut result = Result::new([BASE, OURS, THEIRS]);
        let place = |result: &mut Result, line, column| {
            result.run(Command::SetCaret {
                caret_position: TextPosition { line, column },
                select: false,
            });
        };
        place(&mut result, 0, 0);
        result.run(Command::Insert("а\nб\n".into()));
        assert_eq!(result.state(), ConflictState::Open);
        assert_eq!(result.conflict().lines, 4..5);
        place(&mut result, 4, 1);
        result.run(Command::Type("x".into()));
        assert_eq!(result.state(), ConflictState::Edited);
        result.run(Command::NewLine);
        assert_eq!(result.conflict().lines, 4..6);
        result.check();
    }

    /// У обеих сторон новые строки на одном месте: предка у конфликта нет, и он пуст.
    #[test]
    fn conflict_without_a_base_grows_and_shrinks() {
        for (base, ours, theirs) in [
            ("1\n2\n", "1\nа\n2\n", "1\nб\nв\n2\n"),
            ("1", "1\nа", "1\nб\nв"),
            ("", "а\n", "б\n"),
        ] {
            let mut result = Result::new([base, ours, theirs]);
            assert_eq!(result.state(), ConflictState::Open, "{base:?}");
            for side in [MergeSide::Ours, MergeSide::Theirs, MergeSide::Ours] {
                result.take(side);
                assert_eq!(result.state(), ConflictState::Taken(side), "{base:?}");
                let expected = if side == MergeSide::Ours {
                    ours
                } else {
                    theirs
                };
                assert_eq!(result.text(), expected);
                result.check();
            }
            for _ in 0..3 {
                result.run(Command::Undo);
            }
            assert_eq!(result.state(), ConflictState::Open, "{base:?}");
            result.check();
        }
    }

    #[test]
    fn blocks_are_found_again_in_a_text_solved_before() {
        let versions = [BASE, OURS, THEIRS].map(text);
        let (result_text, blocks) = merged_text(&versions[0], &versions[1], &versions[2]);
        let current = text("ноль\nновая\n1\nтва\nтри\n3\n4\n6\nсвоё\n");
        let current_blocks = placed_blocks(&blocks, &text(&result_text), &current);
        let conflict = current_blocks.iter().find(|it| it.is_conflict()).unwrap();
        assert_eq!(conflict.lines, 3..5);
        let state = conflict_state(
            conflict,
            (&versions[0], &versions[1], &versions[2]),
            &current,
        );
        assert_eq!(state, ConflictState::Taken(MergeSide::Theirs));
    }
}
