//! Правка строк целиком: комментарий.

use super::{Editor, carets::Caret};
use crate::buffer::TextPosition;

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
        let carets = old_carets.iter().map(|caret| caret.moved(new_position));
        self.set_carets(carets.collect());
        self.join_edits(undo_len_before, &old_carets);

        true
    }
}

/// Соединяет соседние и пересекающиеся куски строк; `blocks` идут по порядку.
fn merge_adjacent(blocks: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(blocks.len());
    for (first, last) in blocks {
        match merged.last_mut() {
            Some((_, merged_last)) if first <= *merged_last + 1 => {
                *merged_last = last.max(*merged_last);
            }
            _ => merged.push((first, last)),
        }
    }

    merged
}

#[cfg(test)]
mod tests {
    use super::super::tests::{place, text};
    use super::super::{CaretRange, Command, Motion};
    use super::*;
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
}
