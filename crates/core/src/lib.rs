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

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(name: &str, content: &str) -> Vec<String> {
        let path = std::env::temp_dir().join(format!("pepe-core-{}-{name}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        let buffer = Buffer::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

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
    fn missing_file_is_an_error() {
        assert!(Buffer::open(Path::new("/nonexistent/pepe")).is_err());
    }
}
