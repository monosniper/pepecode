use std::{
    borrow::Cow,
    fs::File,
    io::{self, BufReader},
    path::{Path, PathBuf},
};

use ropey::Rope;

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
        let line = self.text.line(index);
        let mut end = line.len_chars();
        while end > 0 && matches!(line.char(end - 1), '\n' | '\r') {
            end -= 1;
        }

        line.slice(..end.min(limit)).into()
    }
}

pub enum Command {
    /// Сдвиг области просмотра в строках, возможно дробный: положительный - вниз.
    Scroll(f64),
}

pub struct Editor {
    buffer: Buffer,
    top: f64,
}

impl Editor {
    pub fn new(buffer: Buffer) -> Self {
        Self { buffer, top: 0.0 }
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    /// Позиция области просмотра в строках, возможно дробная.
    pub fn top(&self) -> f64 {
        self.top
    }

    /// Возвращает, изменилось ли состояние.
    pub fn apply(&mut self, command: Command) -> bool {
        let Command::Scroll(lines) = command;
        if !lines.is_finite() {
            return false;
        }
        let last = (self.buffer.line_count() - 1) as f64;
        let top = (self.top + lines).max(0.0).min(last);

        std::mem::replace(&mut self.top, top) != top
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

    #[test]
    fn missing_file_is_an_error() {
        assert!(Buffer::open(Path::new("/nonexistent/pepe")).is_err());
    }
}
