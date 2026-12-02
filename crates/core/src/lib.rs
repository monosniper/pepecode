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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cursor {
    pub line: usize,
    /// Число символов строки слева от курсора.
    pub column: usize,
}

pub enum Motion {
    Left,
    Right,
    /// На число строк: положительное - вниз.
    Lines(isize),
    LineStart,
    LineEnd,
}

pub enum Command {
    /// Сдвиг области просмотра в строках, возможно дробный: положительный - вниз.
    Scroll(f64),
    Move(Motion),
    /// Курсор в заданное место; строка и колонка за пределами файла прижимаются к его границам.
    Place(Cursor),
}

pub struct Editor {
    buffer: Buffer,
    top: f64,
    cursor: Cursor,
    /// Колонка, к которой курсор стремится при движении по строкам.
    goal: usize,
}

impl Editor {
    pub fn new(buffer: Buffer) -> Self {
        Self {
            buffer,
            top: 0.0,
            cursor: Cursor { line: 0, column: 0 },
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

    /// Возвращает, изменились ли область просмотра или курсор.
    pub fn apply(&mut self, command: Command) -> bool {
        let last = self.buffer.line_count() - 1;
        let Cursor { line, column } = self.cursor;
        let len = |line| self.buffer.content(line).len_chars();
        let vertical = matches!(command, Command::Move(Motion::Lines(_)));
        let (line, column) = match command {
            Command::Scroll(lines) => {
                if !lines.is_finite() {
                    return false;
                }
                let top = (self.top + lines).max(0.0).min(last as f64);

                return std::mem::replace(&mut self.top, top) != top;
            }
            Command::Move(Motion::Lines(lines)) => {
                let line = line.saturating_add_signed(lines).min(last);

                (line, self.goal.min(len(line)))
            }
            Command::Move(Motion::Left) if column > 0 => (line, column - 1),
            Command::Move(Motion::Left) if line > 0 => (line - 1, len(line - 1)),
            Command::Move(Motion::Right) if column < len(line) => (line, column + 1),
            Command::Move(Motion::Right) if line < last => (line + 1, 0),
            Command::Move(Motion::Left | Motion::Right) => (line, column),
            Command::Move(Motion::LineStart) => (line, 0),
            Command::Move(Motion::LineEnd) => (line, len(line)),
            Command::Place(cursor) => {
                let line = cursor.line.min(last);

                (line, cursor.column.min(len(line)))
            }
        };
        if !vertical {
            self.goal = column;
        }
        let cursor = Cursor { line, column };

        std::mem::replace(&mut self.cursor, cursor) != cursor
    }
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
        editor.apply(Command::Move(motion));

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
        assert!(!editor.apply(Command::Move(Motion::Right)));
        assert_eq!(moved(&mut editor, Motion::LineStart), (1, 0));
        assert_eq!(moved(&mut editor, Motion::Left), (0, 2));
        assert_eq!(moved(&mut editor, Motion::LineStart), (0, 0));
        assert!(!editor.apply(Command::Move(Motion::Left)));
    }

    #[test]
    fn cursor_keeps_its_column_across_shorter_lines() {
        let mut editor = Editor::new(buffer("goal", "длинная строка\nкор\nещё длинная"));
        editor.apply(Command::Place(Cursor {
            line: 0,
            column: 10,
        }));

        assert_eq!(moved(&mut editor, Motion::Lines(1)), (1, 3));
        assert_eq!(moved(&mut editor, Motion::Lines(1)), (2, 10));
        assert_eq!(moved(&mut editor, Motion::Lines(10)), (2, 10));
        assert_eq!(moved(&mut editor, Motion::Lines(-10)), (0, 10));
    }

    #[test]
    fn horizontal_move_resets_the_kept_column() {
        let mut editor = Editor::new(buffer("reset", "длинная строка\nкор\nещё длинная"));
        editor.apply(Command::Place(Cursor {
            line: 0,
            column: 10,
        }));
        editor.apply(Command::Move(Motion::Lines(1)));
        editor.apply(Command::Move(Motion::Left));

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
            assert!(!editor.apply(Command::Move(motion)));
        }
        let mut editor = Editor::new(buffer("extreme", "а\nб\nв"));

        assert_eq!(moved(&mut editor, Motion::Lines(isize::MAX)), (2, 0));
        assert_eq!(moved(&mut editor, Motion::Lines(isize::MIN)), (0, 0));
    }

    #[test]
    fn placed_cursor_stays_inside_the_file() {
        let mut editor = Editor::new(buffer("place", "раз\nдва"));

        assert!(editor.apply(Command::Place(Cursor { line: 9, column: 9 })));
        assert_eq!(editor.cursor(), Cursor { line: 1, column: 3 });
        assert!(!editor.apply(Command::Place(Cursor { line: 1, column: 3 })));
    }

    #[test]
    fn missing_file_is_an_error() {
        assert!(Buffer::open(Path::new("/nonexistent/pepe")).is_err());
    }
}
