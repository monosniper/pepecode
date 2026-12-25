//! Правка строк целиком: комментарий, отступ и перенос.

use std::ops::Range;

use super::{Editor, carets::Caret};
use crate::{IndentStyle, buffer::TextPosition, cells};

/// Знаки, которыми язык отмечает комментарий в одной строке.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommentMarks {
    pub open: &'static str,
    /// Закрывающий знак; `None` - комментарий идёт до конца строки.
    pub close: Option<&'static str>,
}

/// Строка, в которой комментарий можно поставить или снять. Места и длины - в символах.
struct CommentLine {
    line: usize,
    /// Первый непробельный знак и место за последним.
    start: usize,
    end: usize,
    /// Длины открывающего и закрывающего знаков вместе с одним пробелом внутри; `None` - строка не
    /// закомментирована.
    marks: Option<(usize, usize)>,
}

impl CommentLine {
    /// Разбирает строку `line` с текстом `text`. `None` - строка пустая или комментарий внутри неё
    /// не даёт обернуть её в блочный.
    fn new(line: usize, text: &str, marks: CommentMarks) -> Option<Self> {
        let from_start = text.trim_start();
        let content = from_start.trim_end();
        if content.is_empty() {
            return None;
        }
        let start = text.chars().count() - from_start.chars().count();
        let is_free = |text: &str| {
            !text.contains(marks.open) && marks.close.is_none_or(|close| !text.contains(close))
        };
        let inner = match marks.close {
            Some(close) => (content.strip_prefix(marks.open))
                .and_then(|rest| rest.strip_suffix(close))
                .filter(|inner| is_free(inner)),
            None => from_start.strip_prefix(marks.open),
        };
        // `///`, `//!`, `#!` и `/**` - не закомментированный код: без знака от них остался бы мусор.
        let inner = inner.filter(|inner| {
            !inner.starts_with('!') && !inner.starts_with(|ch| marks.open.ends_with(ch))
        });
        if inner.is_none() && marks.close.is_some() && !is_free(content) {
            return None;
        }
        let lengths = inner.map(|inner| {
            let rest = inner.strip_prefix(' ');
            let close = marks.close.map_or(0, |close| {
                close.len() + usize::from(rest.unwrap_or(inner).ends_with(' '))
            });

            (marks.open.len() + usize::from(rest.is_some()), close)
        });

        Some(Self {
            line,
            start,
            end: start + content.chars().count(),
            marks: lengths,
        })
    }
}

impl Editor {
    /// Строки курсоров и выделений: первая и последняя каждого непрерывного куска, по порядку.
    fn line_blocks(&self) -> Vec<(usize, usize)> {
        let mut lines: Vec<(usize, usize)> = self.all_carets().iter().map(Caret::lines).collect();
        lines.sort_unstable();

        merge_adjacent(lines)
    }

    /// Ставит курсоры `carets` на места, которые даёт `new_position`: они едут вместе с текстом
    /// строк.
    fn move_carets(
        &mut self,
        carets: &[Caret],
        new_position: impl Fn(TextPosition) -> TextPosition,
    ) {
        let moved_carets = carets
            .iter()
            .map(|caret| caret.with_positions(&new_position));
        self.set_carets(moved_carets.collect());
    }

    /// См. `Command::ToggleComment`.
    pub(super) fn toggle_comment(&mut self, marks: CommentMarks) -> bool {
        let mut lines: Vec<CommentLine> = (self.line_blocks().into_iter())
            .flat_map(|(first, last)| first..=last)
            .filter_map(|line| {
                let text = self.buffer.line(line, 0..self.len(line));

                CommentLine::new(line, &text, marks)
            })
            .collect();
        let uncomments = lines.iter().all(|line| line.marks.is_some());
        // Блочный комментарий в такой же не вкладывается.
        if !uncomments && marks.close.is_some() {
            lines.retain(|line| line.marks.is_none());
        }
        let (old_carets, undo_len_before) = (self.all_carets(), self.undo.len());
        let index =
            |editor: &Self, line, column| editor.buffer.index(TextPosition { line, column });
        for &CommentLine {
            line,
            start,
            end,
            marks: lengths,
        } in lines.iter().rev()
        {
            let (start, end) = (index(self, line, start), index(self, line, end));
            match lengths.filter(|_| uncomments) {
                Some((open, close)) => {
                    self.edit(end - close..end, "", false);
                    self.edit(start..start + open, "", false);
                }
                None => {
                    if let Some(close) = marks.close {
                        self.edit(end..end, &format!(" {close}"), false);
                    }
                    self.edit(start..start, &format!("{} ", marks.open), false);
                }
            }
        }
        if self.undo.len() == undo_len_before {
            return false;
        }
        // Курсор и край выделения остаются на своём знаке.
        let new_position = |position: TextPosition| {
            let Ok(index) = lines.binary_search_by_key(&position.line, |line| line.line) else {
                return position;
            };
            let (line, column) = (&lines[index], position.column);
            let column = match line.marks.filter(|_| uncomments) {
                Some((open, close)) => {
                    let removed_before = |start: usize, len| column.saturating_sub(start).min(len);

                    column
                        - removed_before(line.start, open)
                        - removed_before(line.end - close, close)
                }
                None => {
                    let open = usize::from(column >= line.start) * (marks.open.len() + 1);
                    let close = marks.close.map_or(0, |close| close.len() + 1);

                    column + open + usize::from(column > line.end) * close
                }
            };

            TextPosition { column, ..position }
        };
        self.move_carets(&old_carets, new_position);
        self.join_edits(undo_len_before, &old_carets);

        true
    }

    /// См. `Command::Indent`: сдвиг строк выделений.
    pub(super) fn indent_lines(&mut self) -> bool {
        let unit = self.indentation.unit();
        let unit_len = unit.chars().count();
        let (old_carets, undo_len_before) = (self.all_carets(), self.undo.len());
        // Сдвинутая строка и место вставки в ней, с конца текста к началу. Таб встаёт перед
        // отступом, а пробелы за ним: до таба они не сдвинули бы текст.
        let mut inserts: Vec<(usize, usize)> = Vec::new();
        let lines = (self.line_blocks().into_iter()).flat_map(|(first, last)| first..=last);
        for line in lines.rev().filter(|&line| self.len(line) > 0) {
            let column = match self.indentation.style {
                IndentStyle::Tabs => 0,
                IndentStyle::Spaces => self.indent(line, usize::MAX).len(),
            };
            inserts.push((line, column));
        }
        for &(line, column) in &inserts {
            let index = self.buffer.index(TextPosition { line, column });
            self.edit(index..index, unit, false);
        }
        if inserts.is_empty() {
            return false;
        }
        // Курсор в начале строки остаётся там: выделенная целиком строка остаётся выделенной.
        let new_position = |position: TextPosition| {
            let index = inserts.binary_search_by(|(line, _)| position.line.cmp(line));
            let column = match index {
                Ok(index) if position.column > 0 && position.column >= inserts[index].1 => {
                    position.column + unit_len
                }
                _ => position.column,
            };

            TextPosition { column, ..position }
        };
        self.move_carets(&old_carets, new_position);
        self.join_edits(undo_len_before, &old_carets);

        true
    }

    /// См. `Command::Unindent`.
    pub(super) fn unindent(&mut self) -> bool {
        let (step, tab_width) = (self.indentation.unit_width(), self.indentation.tab_width);
        let (old_carets, undo_len_before) = (self.all_carets(), self.undo.len());
        // Сдвинутая строка, прежняя и новая длина её отступа, с конца текста к началу.
        let mut indents: Vec<(usize, usize, usize)> = Vec::new();
        let lines = (self.line_blocks().into_iter()).flat_map(|(first, last)| first..=last);
        for line in lines.rev() {
            let indent = self.indent(line, usize::MAX);
            let width = cells::advance(&indent, 0, tab_width).saturating_sub(step);
            // Остаётся начало отступа, а таб, который дальше нужного, заменяют пробелы.
            let (kept_end, kept_width) = cells::graphemes(&indent, 0, tab_width)
                .take_while(|grapheme| grapheme.end <= width)
                .last()
                .map_or((0, 0), |grapheme| (grapheme.next(), grapheme.end));
            let spaces = " ".repeat(width - kept_width);
            let start = self.buffer.index(TextPosition { line, column: 0 });
            if self.edit(start + kept_end..start + indent.len(), &spaces, false) {
                indents.push((line, indent.len(), kept_end + spaces.len()));
            }
        }
        if indents.is_empty() {
            return false;
        }
        let new_position = |position: TextPosition| {
            let Ok(index) = indents.binary_search_by(|(line, ..)| position.line.cmp(line)) else {
                return position;
            };
            let ((_, old_len, new_len), column) = (indents[index], position.column);
            let column = match column >= old_len {
                true => column - old_len + new_len,
                false => column.saturating_sub(old_len.saturating_sub(new_len)),
            };

            TextPosition { column, ..position }
        };
        self.move_carets(&old_carets, new_position);
        self.join_edits(undo_len_before, &old_carets);

        true
    }

    /// См. `Command::MoveLines`.
    pub(super) fn move_lines(&mut self, down: bool) -> bool {
        // Свёртка, видимая строка которой переносится, едет целиком.
        let blocks = self.line_blocks().into_iter().map(|(first, last)| {
            let fold = self.folds.iter().find(|fold| fold.head == last);

            (first, fold.map_or(last, |fold| fold.last))
        });
        let blocks = merge_adjacent(blocks.collect());
        let (old_carets, undo_len_before) = (self.all_carets(), self.undo.len());
        let offsets: Vec<isize> = (blocks.iter())
            .map(|&block| {
                let neighbour = self.neighbour(block, down);

                neighbour.map_or(0, |neighbour| self.swap_blocks(block, neighbour))
            })
            .collect();
        if self.undo.len() == undo_len_before {
            return false;
        }
        self.folds.sort_unstable_by_key(|fold| fold.head);
        let last_line = self.buffer.line_count() - 1;
        let carets = old_carets.iter().map(|caret| {
            let (first, _) = caret.lines();
            let offset = offsets[blocks.partition_point(|block| block.0 <= first) - 1];

            caret.with_positions(|position| {
                let line = position.line.saturating_add_signed(offset);
                match line > last_line {
                    // Выделение кончалось в начале строки под блоком, а блок теперь последний.
                    true => TextPosition {
                        line: last_line,
                        column: self.len(last_line),
                    },
                    false => TextPosition { line, ..position },
                }
            })
        });
        self.set_carets(carets.collect());
        self.join_edits(undo_len_before, &old_carets);

        true
    }

    /// Строка над блоком `block` или под ним, вместе со свёрнутыми под ней; `None` - блок у края
    /// текста.
    fn neighbour(&self, (first, last): (usize, usize), down: bool) -> Option<(usize, usize)> {
        let line = match down {
            true => Some(last + 1).filter(|&line| line < self.buffer.line_count())?,
            false => first.checked_sub(1)?,
        };
        let fold = (self.folds.iter()).find(|fold| fold.head <= line && line <= fold.last);

        Some(fold.map_or((line, line), |fold| (fold.head, fold.last)))
    }

    /// Меняет местами блоки строк `block` и соседний `neighbour` вместе со свёртками в них. Правится
    /// только текст соседа, поэтому цвета и отметки блока остаются на своих строках. Возвращает
    /// сдвиг `block`.
    fn swap_blocks(&mut self, block: (usize, usize), neighbour: (usize, usize)) -> isize {
        let down = neighbour.0 > block.0;
        let (upper, lower) = match down {
            true => (block, neighbour),
            false => (neighbour, block),
        };
        let line_start = |line| self.buffer.text.line_to_char(line);
        let (upper_start, lower_start) = (line_start(upper.0), line_start(lower.0));
        let upper_end = line_start(upper.1) + self.len(upper.1);
        let end = line_start(lower.1 + 1);
        let text = |range: Range<usize>| self.buffer.text.slice(range).to_string();
        // У последней строки текста нет перевода строки: он достаётся ей от той, что стояла выше.
        let is_at_end = lower.1 + 1 == self.buffer.line_count();
        let line_break = text(upper_end..lower_start);
        let (removed, inserted, text) = match (down, is_at_end) {
            (true, false) => (lower_start..end, upper_start, text(lower_start..end)),
            (true, true) => (
                upper_end..end,
                upper_start,
                text(lower_start..end) + &line_break,
            ),
            (false, false) => (
                upper_start..lower_start,
                end,
                text(upper_start..lower_start),
            ),
            (false, true) => (
                upper_start..lower_start,
                end,
                line_break + &text(upper_start..upper_end),
            ),
        };
        // Первой идёт правка ближе к концу: место другой она не сдвигает.
        if down {
            self.remove_lines(removed.clone());
        }
        self.edit(
            inserted..inserted,
            &self.separate_line_breaks(text, inserted..inserted),
            false,
        );
        if !down {
            self.remove_lines(removed);
        }
        let block_len = (block.1 - block.0 + 1) as isize;
        let neighbour_len = (neighbour.1 - neighbour.0 + 1) as isize;
        let sign = if down { 1 } else { -1 };
        let (block_offset, neighbour_offset) = (sign * neighbour_len, -sign * block_len);
        for fold in &mut self.folds {
            let offset = match fold.head {
                head if (block.0..=block.1).contains(&head) => block_offset,
                head if (neighbour.0..=neighbour.1).contains(&head) => neighbour_offset,
                _ => continue,
            };
            fold.shift(offset);
        }

        block_offset
    }

    /// Убирает символы `range`. Одиночные `\r` и `\n` по краям остаются двумя переводами строки.
    fn remove_lines(&mut self, range: Range<usize>) {
        let rope = &self.buffer.text;
        let is_joined = range.start > 0
            && range.end < rope.len_chars()
            && (rope.char(range.start - 1), rope.char(range.end)) == ('\r', '\n');

        self.edit(range, if is_joined { "\n" } else { "" }, false);
    }
}

/// Соединяет соседние и пересекающиеся куски строк; `blocks` идут по порядку.
fn merge_adjacent(blocks: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    let mut merged_blocks: Vec<(usize, usize)> = Vec::with_capacity(blocks.len());
    for (first, last) in blocks {
        match merged_blocks.last_mut() {
            Some((_, merged_last)) if first <= *merged_last + 1 => {
                *merged_last = last.max(*merged_last);
            }
            _ => merged_blocks.push((first, last)),
        }
    }

    merged_blocks
}

#[cfg(test)]
mod tests {
    use super::super::tests::{move_caret, place, text};
    use super::super::{CaretRange, Command, Motion};
    use super::*;
    use crate::Indentation;
    use crate::buffer::tests::buffer;

    const SLASHES: CommentMarks = CommentMarks {
        open: "//",
        close: None,
    };
    const HASH: CommentMarks = CommentMarks {
        open: "#",
        close: None,
    };
    const CSS: CommentMarks = CommentMarks {
        open: "/*",
        close: Some("*/"),
    };

    type LineColumn = (usize, usize);

    fn at(line: usize, column: usize) -> TextPosition {
        TextPosition { line, column }
    }

    fn select(editor: &mut Editor, ranges: &[(LineColumn, LineColumn)]) {
        let ranges = ranges.iter().map(|&(anchor, position)| CaretRange {
            anchor: at(anchor.0, anchor.1),
            position: at(position.0, position.1),
        });
        editor.apply(Command::SetCarets(ranges.collect()));
    }

    /// Края выделений и курсоры по порядку добавления.
    fn carets(editor: &Editor) -> Vec<(LineColumn, LineColumn)> {
        let pair = |position: TextPosition| (position.line, position.column);

        (editor.carets())
            .map(|caret| (pair(caret.anchor), pair(caret.position)))
            .collect()
    }

    /// Текст после комментария, поставленного на все строки файла.
    fn toggled(name: &str, file: &str, marks: CommentMarks) -> String {
        let mut editor = Editor::new(buffer(name, file));
        editor.apply(Command::SelectAll);
        editor.apply(Command::ToggleComment(marks));

        text(&editor)
    }

    #[test]
    fn comment_goes_after_the_indent_of_each_line_and_comes_off() {
        let file = "a\n    b\n\n  \t\n\tc\r\nd";
        let mut editor = Editor::new(buffer("comment", file));
        editor.apply(Command::SelectAll);
        assert!(editor.apply(Command::ToggleComment(SLASHES)));
        assert_eq!(text(&editor), "// a\n    // b\n\n  \t\n\t// c\r\n// d");
        assert!(editor.apply(Command::ToggleComment(SLASHES)));
        assert_eq!(text(&editor), file);
        editor.apply(Command::Undo);
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), file);
        assert_eq!(carets(&editor), [((0, 0), (5, 1))], "выделение вернулось");
        assert!(!editor.apply(Command::Undo), "по записи на команду");
        editor.apply(Command::Redo);
        assert_eq!(text(&editor), "// a\n    // b\n\n  \t\n\t// c\r\n// d");
    }

    #[test]
    fn one_plain_line_gets_everything_commented_again() {
        assert_eq!(toggled("mixed", "// a\nb", SLASHES), "// // a\n// b");
        assert_eq!(toggled("tight", "//a\n//  b\n// ", SLASHES), "a\n b\n");
    }

    #[test]
    fn documentation_and_shebang_are_not_commented_code() {
        assert_eq!(
            toggled("docs", "/// a\n//! b\n// c", SLASHES),
            "// /// a\n// //! b\n// // c"
        );
        assert_eq!(toggled("shebang", "#!/bin/sh", HASH), "# #!/bin/sh");
    }

    #[test]
    fn block_marks_surround_each_line() {
        let file = "a {\r\n  b: c;  \r\n}";
        let commented = "/* a { */\r\n  /* b: c; */  \r\n/* } */";
        assert_eq!(toggled("block", file, CSS), commented);
        assert_eq!(toggled("block-off", commented, CSS), file);
        assert_eq!(toggled("block-tight", "/*a*/\n/**/", CSS), "a\n");
        // Комментарии не вкладываются: строка с чужим не трогается, закомментированная остаётся.
        assert_eq!(
            toggled("block-inner", "a /* b */\n/* c */\nd", CSS),
            "a /* b */\n/* c */\n/* d */"
        );
        assert_eq!(
            toggled("block-two", "/* a */ b /* c */", CSS),
            "/* a */ b /* c */"
        );
    }

    #[test]
    fn selection_ending_before_a_line_leaves_that_line_alone() {
        let mut editor = Editor::new(buffer("comment-end", "a\nb\nc"));
        select(&mut editor, &[((0, 1), (2, 0))]);
        editor.apply(Command::ToggleComment(SLASHES));
        assert_eq!(text(&editor), "// a\n// b\nc");
        assert_eq!(carets(&editor), [((0, 4), (2, 0))]);
    }

    #[test]
    fn carets_stay_on_their_characters() {
        let mut editor = Editor::new(buffer("comment-carets", "  ab\nx\ncd  \n"));
        // Два курсора на одной строке ставят один комментарий.
        select(
            &mut editor,
            &[((0, 1), (0, 1)), ((0, 3), (0, 3)), ((2, 2), (2, 4))],
        );
        editor.apply(Command::ToggleComment(CSS));
        assert_eq!(text(&editor), "  /* ab */\nx\n/* cd */  \n");
        assert_eq!(
            carets(&editor),
            [((0, 1), (0, 1)), ((0, 6), (0, 6)), ((2, 5), (2, 10))]
        );
        editor.apply(Command::ToggleComment(CSS));
        assert_eq!(text(&editor), "  ab\nx\ncd  \n");
        assert_eq!(
            carets(&editor),
            [((0, 1), (0, 1)), ((0, 3), (0, 3)), ((2, 2), (2, 4))]
        );
        editor.apply(Command::Undo);
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "  ab\nx\ncd  \n");
        assert_eq!(editor.caret_count(), 3);
        // Курсор внутри знака при снятии встаёт на начало текста.
        let mut editor = Editor::new(buffer("comment-inside", "// ab"));
        place(&mut editor, 0, 1, false);
        editor.apply(Command::ToggleComment(SLASHES));
        assert_eq!(carets(&editor), [((0, 0), (0, 0))]);
    }

    #[test]
    fn nothing_to_comment_is_not_an_edit() {
        let mut editor = Editor::new(buffer("comment-blank", "\n  \n"));
        editor.apply(Command::SelectAll);
        assert!(!editor.apply(Command::ToggleComment(SLASHES)));
        assert!(!editor.apply(Command::Undo));
        editor.apply(Command::Move {
            motion: Motion::FileStart,
            select: false,
        });
        assert!(!editor.apply(Command::ToggleComment(SLASHES)));
        assert!(!editor.is_dirty());
    }

    /// Редактор текста `file`, где выделено всё, а шаг отступа - `size` пробелов или таб.
    fn selected_with_indent(file: &str, style: IndentStyle, size: usize, tab: usize) -> Editor {
        let mut editor = Editor::new(buffer("unindent", file));
        editor.apply(Command::SetIndentation(Indentation {
            style,
            size,
            tab_width: tab,
        }));
        editor.apply(Command::SelectAll);

        editor
    }

    #[test]
    fn each_line_moves_left_by_one_step_and_not_past_the_edge() {
        let file = "        a\n      b\n  c\nd\n\n     \r\n\te";
        let mut editor = selected_with_indent(file, IndentStyle::Spaces, 4, 4);
        assert!(editor.apply(Command::Unindent));
        assert_eq!(text(&editor), "    a\n  b\nc\nd\n\n \r\ne");
        assert!(editor.apply(Command::Unindent));
        assert_eq!(text(&editor), "a\nb\nc\nd\n\n\r\ne");
        assert!(!editor.apply(Command::Unindent), "отступов больше нет");
        editor.apply(Command::Undo);
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), file);
        assert_eq!(carets(&editor), [((0, 0), (6, 2))]);
        assert!(!editor.apply(Command::Undo), "по записи на команду");
        editor.apply(Command::Redo);
        assert_eq!(text(&editor), "    a\n  b\nc\nd\n\n \r\ne");
    }

    #[test]
    fn step_is_measured_in_cells_when_tabs_and_spaces_mix() {
        let unindented = |file: &str, style, size, tab_width| {
            let mut editor = selected_with_indent(file, style, size, tab_width);
            editor.apply(Command::Unindent);

            text(&editor)
        };
        let (tabs, spaces) = (IndentStyle::Tabs, IndentStyle::Spaces);
        // Шаг таба - его ширина, выравнивание пробелами остаётся.
        assert_eq!(
            unindented("\t\ta\n\t  b\n    c\n  d", tabs, 2, 4),
            "\ta\n  b\nc\nd"
        );
        assert_eq!(unindented("\t\ta\n        b", tabs, 4, 8), "\ta\nb");
        // Пробелы перед табом ширины строке не добавляют.
        assert_eq!(unindented("  \ta\n  \t\tb", spaces, 4, 4), "a\n  \tb");
        // Таб шире шага: остаток ширины занимают пробелы.
        assert_eq!(unindented("\ta\n\t\tb", spaces, 2, 8), "      a\n\t      b");
        // Неразрывный пробел - не отступ.
        assert_eq!(unindented("\u{a0}a", spaces, 4, 4), "\u{a0}a");
    }

    #[test]
    fn selected_lines_move_right_and_stay_selected() {
        let mut editor = selected_with_indent("ab\n\n  cd\n\tef\ngh", IndentStyle::Spaces, 4, 4);
        select(&mut editor, &[((0, 1), (4, 0))]);
        assert!(editor.apply(Command::Indent));
        assert_eq!(text(&editor), "    ab\n\n      cd\n\t    ef\ngh");
        assert_eq!(carets(&editor), [((0, 5), (4, 0))]);
        editor.apply(Command::Unindent);
        assert_eq!(text(&editor), "ab\n\n  cd\n\tef\ngh");
        editor.apply(Command::Undo);
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "ab\n\n  cd\n\tef\ngh", "один шаг отмены");
        assert_eq!(carets(&editor), [((0, 1), (4, 0))]);
        // Край в начале строки там и остаётся, курсор в отступе - перед новыми пробелами.
        select(&mut editor, &[((0, 0), (2, 1))]);
        editor.apply(Command::Indent);
        assert_eq!(carets(&editor), [((0, 0), (2, 1))]);
        // Строка с одним курсором сдвигается вместе с выделенными.
        let mut editor = selected_with_indent("ab\ncd\nef", IndentStyle::Tabs, 4, 4);
        select(&mut editor, &[((0, 0), (1, 1)), ((2, 1), (2, 1))]);
        editor.apply(Command::Indent);
        assert_eq!(text(&editor), "\tab\n\tcd\n\tef");
        assert_eq!(carets(&editor), [((0, 0), (1, 2)), ((2, 2), (2, 2))]);
        // Выделение внутри строки по-прежнему заменяется отступом.
        select(&mut editor, &[((0, 1), (0, 3))]);
        editor.apply(Command::Indent);
        assert_eq!(text(&editor), "\t\t\n\tcd\n\tef");
        // В пустых строках сдвигать нечего.
        let mut editor = selected_with_indent("\n\n\n", IndentStyle::Tabs, 4, 4);
        select(&mut editor, &[((0, 0), (2, 0))]);
        assert!(!editor.apply(Command::Indent));
    }

    #[test]
    fn carets_move_left_with_their_lines() {
        let mut editor = Editor::new(buffer(
            "unindent-carets",
            "    ab\nx\n      cd\n    e\n    f",
        ));
        // Два курсора одной строки сдвигают её один раз.
        let caret = |line, column| ((line, column), (line, column));
        let ranges = [caret(0, 2), caret(0, 5), ((3, 0), (2, 7))];
        select(&mut editor, &ranges);
        assert!(editor.apply(Command::Unindent));
        assert_eq!(text(&editor), "ab\nx\n  cd\n    e\n    f");
        assert_eq!(
            carets(&editor),
            [caret(0, 0), caret(0, 1), ((3, 0), (2, 3))],
            "строка, в начале которой кончается выделение, стоит на месте"
        );
        editor.apply(Command::Undo);
        assert_eq!(carets(&editor), ranges);
        // Пробелов вместо таба бывает больше, чем было символов: курсор остаётся у своего знака.
        let mut editor = selected_with_indent("\tab", IndentStyle::Spaces, 2, 8);
        select(&mut editor, &[caret(0, 0), caret(0, 2)]);
        editor.apply(Command::Unindent);
        assert_eq!(carets(&editor), [caret(0, 0), caret(0, 7)]);
        // Курсор стремится к новой колонке.
        let mut editor = Editor::new(buffer("unindent-goal", "x\nx\n      cd\n    e"));
        select(&mut editor, &[caret(2, 6)]);
        editor.apply(Command::Unindent);
        assert_eq!(move_caret(&mut editor, Motion::Lines(1)), (3, 2));
    }

    fn move_lines(editor: &mut Editor, down: bool) -> bool {
        editor.apply(Command::MoveLines { down })
    }

    #[test]
    fn line_moves_with_its_caret_and_stops_at_the_edges() {
        let mut editor = Editor::new(buffer("move", "a\nbb\r\nc"));
        place(&mut editor, 1, 2, false);
        assert!(move_lines(&mut editor, true));
        assert_eq!(text(&editor), "a\nc\r\nbb");
        assert_eq!(carets(&editor), [((2, 2), (2, 2))]);
        assert!(!move_lines(&mut editor, true));
        assert!(move_lines(&mut editor, false));
        assert!(move_lines(&mut editor, false));
        assert_eq!(text(&editor), "bb\r\na\nc");
        assert!(!move_lines(&mut editor, false));
        for expected in ["a\nbb\r\nc", "a\nc\r\nbb", "a\nbb\r\nc"] {
            editor.apply(Command::Undo);
            assert_eq!(text(&editor), expected);
        }
        assert_eq!(carets(&editor), [((1, 2), (1, 2))]);
        assert!(!editor.apply(Command::Undo));
        editor.apply(Command::Redo);
        assert_eq!(text(&editor), "a\nc\r\nbb");
    }

    #[test]
    fn selected_lines_move_together_with_the_selection() {
        let mut editor = Editor::new(buffer("move-block", "a\nb\nc\nd"));
        // Строка, в начале которой кончается выделение, в блок не входит.
        select(&mut editor, &[((2, 0), (0, 1))]);
        move_lines(&mut editor, true);
        assert_eq!(text(&editor), "c\na\nb\nd");
        assert_eq!(carets(&editor), [((3, 0), (1, 1))]);
        move_lines(&mut editor, true);
        assert_eq!(text(&editor), "c\nd\na\nb");
        assert_eq!(carets(&editor), [((3, 1), (2, 1))], "под блоком строк нет");
        move_lines(&mut editor, false);
        assert_eq!(text(&editor), "c\na\nb\nd");
        assert_eq!(carets(&editor), [((2, 1), (1, 1))]);
    }

    #[test]
    fn carets_on_neighbouring_lines_move_one_block() {
        let mut editor = Editor::new(buffer("move-carets", "a\nbb\nc\nd\ne\nf"));
        let caret = |line, column| ((line, column), (line, column));
        select(
            &mut editor,
            &[caret(1, 0), caret(1, 2), caret(2, 1), caret(4, 0)],
        );
        move_lines(&mut editor, false);
        assert_eq!(text(&editor), "bb\nc\na\ne\nd\nf");
        let moved_carets = [caret(0, 0), caret(0, 2), caret(1, 1), caret(3, 0)];
        assert_eq!(carets(&editor), moved_carets);
        // Верхний блок стоит у края, нижний идёт дальше, пока не упрётся в него.
        move_lines(&mut editor, false);
        assert_eq!(text(&editor), "bb\nc\ne\na\nd\nf");
        assert!(!move_lines(&mut editor, false));
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "bb\nc\na\ne\nd\nf");
        assert_eq!(carets(&editor), moved_carets);
    }

    #[test]
    fn folded_blocks_move_and_are_passed_whole() {
        let mut editor = Editor::new(buffer("move-folds", "0\n1\n2\n3\n4\n5\n6\n7\n8"));
        editor.apply(Command::Fold(1, 2));
        editor.apply(Command::Fold(4, 6));
        editor.apply(Command::Fold(7, 8));
        place(&mut editor, 1, 1, false);
        move_lines(&mut editor, true);
        assert_eq!(text(&editor), "0\n3\n1\n2\n4\n5\n6\n7\n8");
        assert_eq!(editor.folds(), [(2, 3), (4, 6), (7, 8)]);
        move_lines(&mut editor, true);
        assert_eq!(text(&editor), "0\n3\n4\n5\n6\n1\n2\n7\n8");
        assert_eq!(editor.folds(), [(2, 4), (5, 6), (7, 8)]);
        assert_eq!(carets(&editor), [((5, 1), (5, 1))]);
        move_lines(&mut editor, true);
        assert_eq!(text(&editor), "0\n3\n4\n5\n6\n7\n8\n1\n2");
        assert_eq!(editor.folds(), [(2, 4), (5, 6), (7, 8)]);
        assert!(!move_lines(&mut editor, true));
        move_lines(&mut editor, false);
        move_lines(&mut editor, false);
        assert_eq!(text(&editor), "0\n3\n1\n2\n4\n5\n6\n7\n8");
        assert_eq!(editor.folds(), [(2, 3), (4, 6), (7, 8)]);
        // Свёртка внутри выделения едет вместе с ним.
        select(&mut editor, &[((1, 0), (4, 0))]);
        move_lines(&mut editor, false);
        assert_eq!(text(&editor), "3\n1\n2\n0\n4\n5\n6\n7\n8");
        assert_eq!(editor.folds(), [(1, 2), (4, 6), (7, 8)]);
    }

    /// Строки меняются местами при любых переводах строк, и ни одна не пропадает.
    #[test]
    fn lines_survive_any_mix_of_line_breaks() {
        let lines = |editor: &Editor| -> Vec<String> {
            let buffer = editor.buffer();

            (0..buffer.line_count())
                .map(|line| buffer.line(line, 0..usize::MAX).into_owned())
                .collect()
        };
        for number in 0..4usize.pow(5) {
            let pieces = ["a", "b", "\r", "\n"];
            let file: String = (0..5)
                .map(|place| pieces[number / 4usize.pow(place) % 4])
                .collect();
            let mut editor = Editor::new(buffer("move-breaks", &file));
            let initial_lines = lines(&editor);
            for line in 1..initial_lines.len() {
                for (from, to) in [(line, line - 1), (line - 1, line)] {
                    place(&mut editor, from, 0, false);
                    assert!(move_lines(&mut editor, to > from), "{file:?}");
                    let mut expected = initial_lines.clone();
                    expected.swap(from, to);
                    assert_eq!(lines(&editor), expected, "{file:?} {from} {to}");
                    assert_eq!(editor.caret_position(), at(to, 0), "{file:?}");
                    editor.apply(Command::Undo);
                    assert_eq!(text(&editor), file);
                }
            }
        }
    }
}
