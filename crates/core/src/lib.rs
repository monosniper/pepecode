use std::{
    borrow::Cow,
    fs::File,
    io::{self, BufReader},
    path::{Path, PathBuf},
};

use ropey::{Rope, RopeSlice};

pub struct Buffer {
    path: PathBuf,
    text: Rope,
}

impl Buffer {
    pub fn open(path: &Path) -> io::Result<Self> {
        let text = Rope::from_reader(BufReader::new(File::open(path)?))?;

        Ok(Self {
            path: path.to_owned(),
            text,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Число переводов строки плюс один: пустой файл - одна строка, `"a\n"` - две.
    pub fn line_count(&self) -> usize {
        self.text.len_lines()
    }

    /// Первые `limit` символов строки, без завершающего перевода строки.
    pub fn line(&self, index: usize, limit: usize) -> Cow<'_, str> {
        let line = self.content(index);

        line.slice(..line.len_chars().min(limit)).into()
    }

    /// Строка без завершающего перевода строки.
    fn content(&self, index: usize) -> RopeSlice<'_> {
        let line = self.text.line(index);
        let mut len = line.len_chars();
        while len > 0 && matches!(line.char(len - 1), '\n' | '\r') {
            len -= 1;
        }

        line.slice(..len)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cursor {
    pub line: usize,
    /// Число символов строки слева от курсора.
    pub column: usize,
}

pub enum Motion {
    Left,
    Right,
    /// К началу слова слева.
    WordLeft,
    /// К концу слова справа.
    WordRight,
    /// На число строк: положительное - вниз.
    Lines(isize),
    LineStart,
    LineEnd,
    FileStart,
    FileEnd,
}

pub enum Command {
    /// Сдвиг области просмотра в строках, возможно дробный: положительный - вниз.
    Scroll(f64),
    /// Движение курсора; при `select` выделение тянется за ним, иначе снимается.
    Move { motion: Motion, select: bool },
    /// Курсор в заданное место; строка и колонка за пределами файла прижимаются к его границам.
    Place { cursor: Cursor, select: bool },
}

pub struct Editor {
    buffer: Buffer,
    top: f64,
    cursor: Cursor,
    /// Второй край выделения; совпадает с курсором, когда выделения нет.
    anchor: Cursor,
    /// Колонка, к которой курсор стремится при движении по строкам.
    goal: usize,
}

impl Editor {
    pub fn new(buffer: Buffer) -> Self {
        let start = Cursor { line: 0, column: 0 };

        Self {
            buffer,
            top: 0.0,
            cursor: start,
            anchor: start,
            goal: 0,
        }
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    /// Позиция области просмотра в строках, возможно дробная.
    pub fn top(&self) -> f64 {
        self.top
    }

    pub fn cursor(&self) -> Cursor {
        self.cursor
    }

    /// Начало и конец выделения в порядке текста.
    pub fn selection(&self) -> Option<(Cursor, Cursor)> {
        (self.anchor != self.cursor)
            .then(|| (self.anchor.min(self.cursor), self.anchor.max(self.cursor)))
    }

    /// Возвращает, изменились ли область просмотра, курсор или выделение.
    pub fn apply(&mut self, command: Command) -> bool {
        let last = self.buffer.line_count() - 1;
        let (cursor, select, vertical) = match command {
            Command::Scroll(lines) => {
                if !lines.is_finite() {
                    return false;
                }
                let top = (self.top + lines).max(0.0).min(last as f64);

                return std::mem::replace(&mut self.top, top) != top;
            }
            Command::Move { motion, select } => {
                let vertical = matches!(motion, Motion::Lines(_));

                (self.target(motion, select), select, vertical)
            }
            Command::Place { cursor, select } => {
                let line = cursor.line.min(last);
                let column = cursor.column.min(self.len(line));

                (Cursor { line, column }, select, false)
            }
        };
        if !vertical {
            self.goal = cursor.column;
        }
        let anchor = if select { self.anchor } else { cursor };

        (
            std::mem::replace(&mut self.cursor, cursor),
            std::mem::replace(&mut self.anchor, anchor),
        ) != (cursor, anchor)
    }

    /// Место, в которое `motion` приводит курсор.
    fn target(&self, motion: Motion, select: bool) -> Cursor {
        let last = self.buffer.line_count() - 1;
        let Cursor { line, column } = self.cursor;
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
            (Motion::Left, _) => (line, column.saturating_sub(1)),
            (Motion::Right, _) => (line, (column + 1).min(self.len(line))),
            (Motion::WordLeft, _) => {
                let before = self.buffer.content(line).chars_at(column).reversed();

                (line, column - word(before))
            }
            (Motion::WordRight, _) => {
                let after = self.buffer.content(line).chars_at(column);

                (line, column + word(after))
            }
            (Motion::Lines(lines), _) => {
                let line = line.saturating_add_signed(lines).min(last);

                (line, self.goal.min(self.len(line)))
            }
            (Motion::LineStart, _) => (line, 0),
            (Motion::LineEnd, _) => (line, self.len(line)),
            (Motion::FileStart, _) => (0, 0),
            (Motion::FileEnd, _) => (last, self.len(last)),
        };

        Cursor { line, column }
    }

    fn len(&self, line: usize) -> usize {
        self.buffer.content(line).len_chars()
    }
}

/// Число символов в начале `chars`, занятых пробелами и следующим за ними словом:
/// слово - подряд идущие буквы, цифры и `_` либо подряд идущие прочие знаки.
fn word(chars: impl Iterator<Item = char>) -> usize {
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    let mut chars = chars.peekable();
    let mut count = 0;
    while chars.next_if(|ch| ch.is_whitespace()).is_some() {
        count += 1;
    }
    if let Some(first) = chars.peek().map(|&ch| is_word(ch)) {
        while chars
            .next_if(|&ch| !ch.is_whitespace() && is_word(ch) == first)
            .is_some()
        {
            count += 1;
        }
    }

    count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(name: &str, content: &str) -> Buffer {
        let path = std::env::temp_dir().join(format!("pepe-core-{}-{name}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        let buffer = Buffer::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        buffer
    }

    fn lines(name: &str, content: &str) -> Vec<String> {
        let buffer = buffer(name, content);

        (0..buffer.line_count())
            .map(|index| buffer.line(index, 5).into_owned())
            .collect()
    }

    #[test]
    fn splits_on_lf_crlf_and_cr() {
        assert_eq!(
            lines("breaks", "a\r\nпривет мир\nb\rc"),
            ["a", "приве", "b", "c"]
        );
    }

    #[test]
    fn empty_file_is_one_empty_line() {
        assert_eq!(lines("empty", ""), [""]);
    }

    #[test]
    fn trailing_line_break_adds_an_empty_line() {
        assert_eq!(lines("trailing", "a\n"), ["a", ""]);
    }

    #[test]
    fn scroll_stays_within_the_file() {
        let mut editor = Editor::new(buffer("scroll", "a\nb\nc"));

        assert!(editor.apply(Command::Scroll(0.5)));
        assert_eq!(editor.top(), 0.5);
        assert!(editor.apply(Command::Scroll(10.0)));
        assert_eq!(editor.top(), 2.0);
        assert!(!editor.apply(Command::Scroll(10.0)));
        assert!(editor.apply(Command::Scroll(-10.0)));
        assert_eq!(editor.top(), 0.0);
        assert!(!editor.apply(Command::Scroll(-1.0)));
    }

    #[test]
    fn scroll_ignores_a_non_finite_distance() {
        let mut editor = Editor::new(buffer("nan", "a\nb\nc"));
        editor.apply(Command::Scroll(1.5));

        assert!(!editor.apply(Command::Scroll(f64::NAN)));
        assert!(!editor.apply(Command::Scroll(f64::INFINITY)));
        assert_eq!(editor.top(), 1.5);
    }

    fn moved(editor: &mut Editor, motion: Motion) -> (usize, usize) {
        editor.apply(Command::Move {
            motion,
            select: false,
        });

        (editor.cursor().line, editor.cursor().column)
    }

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
        editor.apply(Command::Place {
            cursor: Cursor {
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
        editor.apply(Command::Place {
            cursor: Cursor {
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
        editor.apply(Command::Place {
            cursor: Cursor { line: 1, column: 4 },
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
        editor.apply(Command::Place {
            cursor: Cursor { line: 0, column: 4 },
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
        assert!(editor.apply(Command::Place {
            cursor: Cursor { line: 1, column: 1 },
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

        assert!(editor.apply(Command::Place {
            cursor: Cursor { line: 9, column: 9 },
            select: false
        }));
        assert_eq!(editor.cursor(), Cursor { line: 1, column: 3 });
        assert!(!editor.apply(Command::Place {
            cursor: Cursor { line: 1, column: 3 },
            select: false
        }));
    }

    #[test]
    fn missing_file_is_an_error() {
        assert!(Buffer::open(Path::new("/nonexistent/pepe")).is_err());
    }
}
