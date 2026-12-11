//! Текст файла: чтение в его кодировке, строки, позиция в тексте (`Cursor`), замена, снимок
//! для записи.

use std::{
    borrow::Cow,
    collections::VecDeque,
    fs::File,
    io::{self, Read},
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use ropey::{Rope, RopeSlice};

use crate::{encoding::Encoding, word::is_word};

static REVISIONS: AtomicU64 = AtomicU64::new(1);

#[cfg(feature = "local-revisions")]
thread_local! {
    static LOCAL: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// Номера текстов этого потока - свои, с `from` по порядку: прогон сценария повторяет их в
/// каждом проходе, сколько бы текстов ни открыли другие потоки.
#[cfg(feature = "local-revisions")]
pub fn local_revisions(from: u64) {
    LOCAL.set(Some(from));
}

/// Новый номер текста.
fn next_revision() -> u64 {
    #[cfg(feature = "local-revisions")]
    if let Some(next) = LOCAL.get() {
        LOCAL.set(Some(next + 1));
        return next;
    }

    REVISIONS.fetch_add(1, Ordering::Relaxed)
}

/// Сколько последних правок помнит буфер для `changes_since`.
const CHANGES: usize = 4096;

/// Наибольший файл, читаемый в буфер, в байтах.
pub const LARGEST: u64 = 256 << 20;

/// Место в тексте для сдвига разобранного: строка и столбец в ней в байтах, в единицах UTF-16
/// и в символах.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub line: usize,
    pub byte: usize,
    pub utf16: usize,
    pub chars: usize,
}

/// Правка текста с номером `from`: заменённое от `start` до `old_end` (места в тексте до
/// правки) стало текстом от `start` до `new_end` (места после неё).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub from: u64,
    pub start: Spot,
    pub old_end: Spot,
    pub new_end: Spot,
}

pub struct Buffer {
    pub(crate) path: PathBuf,
    pub(crate) text: Rope,
    /// Перевод строки файла: им разделяются новые строки.
    pub(crate) line_break: &'static str,
    /// Файл прочитан как текст; иначе текст пуст и не правится.
    pub(crate) supported: bool,
    /// Кодировка, в которой текст пишется на диск.
    pub(crate) encoding: Encoding,
    /// Оценка сверху длины самой длинной строки, см. `longest_line`.
    longest: usize,
    /// Номер текста: свой у каждого прочитанного текста и у каждой его правки.
    revision: u64,
    /// Последние правки по порядку.
    changes: VecDeque<Change>,
}

impl Buffer {
    /// Читает файл в кодировке, найденной по его байтам (`encoding::decode`).
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::open_in(path, None)
    }

    /// Читает файл в кодировке `wanted`, если байты в ней читаются, иначе - как `open`. Файл,
    /// не похожий на текст, открывается без текста: см. `is_supported`. Больше `LARGEST` -
    /// `FileTooLarge`.
    pub fn open_in(path: &Path, wanted: Option<Encoding>) -> io::Result<Self> {
        Self::read(path, wanted, LARGEST)
    }

    /// Читает файл не больше `limit` байт: больше - `FileTooLarge`.
    fn read(path: &Path, wanted: Option<Encoding>, limit: u64) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let decoded = crate::encoding::decode(&bytes, wanted);
        let supported = decoded.is_some();
        let (text, encoding) = decoded.unwrap_or((String::new(), Encoding::UTF8));
        let text = Rope::from_str(&text);
        let first = text.line(0);
        let end = |back: usize| first.len_chars().checked_sub(back).map(|at| first.char(at));
        let line_break = match (end(2), end(1)) {
            (Some('\r'), Some('\n')) => "\r\n",
            (_, Some('\r')) => "\r",
            _ => "\n",
        };

        Ok(Self {
            path: path.to_owned(),
            longest: longest(text.lines()),
            revision: next_revision(),
            text,
            line_break,
            supported,
            encoding,
            changes: VecDeque::new(),
        })
    }

    /// Файл, текст которого не читается: его показывает не редактор (картинка, PDF, архив).
    pub fn opaque(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            text: Rope::new(),
            line_break: "\n",
            supported: false,
            encoding: Encoding::UTF8,
            longest: 0,
            revision: next_revision(),
            changes: VecDeque::new(),
        }
    }

    /// Тот же ли текст у `other`: знаки, перевод строки и кодировка.
    pub fn same_text(&self, other: &Buffer) -> bool {
        (self.supported, self.line_break, self.encoding)
            == (other.supported, other.line_break, other.encoding)
            && self.text == other.text
    }

    /// Тот же ли текст и кодировка у снимка `snapshot`.
    pub fn same_as(&self, snapshot: &Snapshot) -> bool {
        self.encoding == snapshot.encoding && self.text == snapshot.text
    }

    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// Прочитан ли файл как текст. Текст неподдерживаемого файла пуст и не правится,
    /// поэтому на диск такой файл не записывается.
    pub fn is_supported(&self) -> bool {
        self.supported
    }

    /// Длина самой длинной строки в символах, оценка сверху: с переводом строки, и после правки,
    /// укоротившей самую длинную строку, не уменьшается. Точный пересчёт стоит прохода по файлу.
    pub fn longest_line(&self) -> usize {
        self.longest
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Перевод строки файла.
    pub fn line_break(&self) -> &'static str {
        self.line_break
    }

    /// Число переводов строки плюс один: пустой файл - одна строка, `"a\n"` - две.
    pub fn line_count(&self) -> usize {
        self.text.len_lines()
    }

    pub(crate) fn len_chars(&self) -> usize {
        self.text.len_chars()
    }

    /// Размер текста в байтах.
    pub fn len_bytes(&self) -> usize {
        self.text.len_bytes()
    }

    /// Число байтов строки перед символом `column`.
    pub fn line_byte(&self, index: usize, column: usize) -> usize {
        let line = self.content(index);

        line.char_to_byte(column.min(line.len_chars()))
    }

    /// Число единиц UTF-16 строки перед символом `column`.
    pub fn line_utf16(&self, index: usize, column: usize) -> usize {
        let line = self.content(index);

        line.char_to_utf16_cu(column.min(line.len_chars()))
    }

    /// Снимок текста для работы вне UI-потока.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            path: self.path.clone(),
            text: self.text.clone(),
            encoding: self.encoding,
            revision: self.revision,
        }
    }

    /// Число символов строки без завершающего перевода строки.
    pub fn line_len(&self, index: usize) -> usize {
        self.content(index).len_chars()
    }

    /// Символы строки с номерами из `range`, без завершающего перевода строки;
    /// часть `range` за концом строки отбрасывается.
    pub fn line(&self, index: usize, range: Range<usize>) -> Cow<'_, str> {
        self.part(index, range).into()
    }

    /// Совпадают ли символы строки с номерами из `range` с `text`.
    pub fn line_is(&self, index: usize, range: Range<usize>, text: &str) -> bool {
        self.part(index, range) == text
    }

    /// Границы слова (`is_word`), в котором стоит символ `column` строки `index`: номера
    /// первого символа и следующего за последним. `None` - символ не из слова.
    pub fn word_at(&self, index: usize, column: usize) -> Option<(usize, usize)> {
        word_in(self.content(index), column)
    }

    /// Куски текста строки без завершающего перевода строки, по порядку.
    pub fn line_chunks(&self, index: usize) -> impl Iterator<Item = &str> + '_ {
        self.content(index).chunks()
    }

    fn part(&self, index: usize, range: Range<usize>) -> RopeSlice<'_> {
        let line = self.content(index);
        let len = line.len_chars();

        line.slice(range.start.min(len)..range.end.min(len))
    }

    /// Строка без завершающего перевода строки.
    pub(crate) fn content(&self, index: usize) -> RopeSlice<'_> {
        trimmed(self.text.line(index))
    }

    /// Номер символа от начала текста.
    pub(crate) fn index(&self, cursor: Cursor) -> usize {
        self.text.line_to_char(cursor.line) + cursor.column
    }

    /// Место символа с номером `index`. Номер между `\r` и `\n` одного перевода строки
    /// даёт конец строки перед ним.
    pub(crate) fn cursor(&self, index: usize) -> Cursor {
        let line = self.text.char_to_line(index);
        let column = index - self.text.line_to_char(line);

        Cursor {
            line,
            column: column.min(self.content(line).len_chars()),
        }
    }

    /// Новый номер текста при его применении: номер прочитанного в другом потоке мог отстать от
    /// правок этого текста.
    pub(crate) fn renumber(&mut self) {
        self.revision = next_revision();
    }

    /// Заменяет символы `range` на `text`.
    pub(crate) fn replace(&mut self, range: Range<usize>, text: &str) {
        let (start, old_end) = (self.spot(range.start), self.spot(range.end));
        self.text.remove(range.clone());
        self.text.insert(range.start, text);
        let end = range.start + text.chars().count();
        let first = self.text.char_to_line(range.start);
        let last = self.text.char_to_line(end);
        let touched = self.text.lines_at(first).take(last - first + 1);
        self.longest = self.longest.max(longest(touched));
        let new_end = self.spot(end);
        let from = std::mem::replace(&mut self.revision, next_revision());
        if self.changes.len() == CHANGES {
            self.changes.pop_front();
        }
        (self.changes).push_back(Change {
            from,
            start,
            old_end,
            new_end,
        });
    }

    fn spot(&self, index: usize) -> Spot {
        let line = self.text.char_to_line(index);
        let first = self.text.line_to_char(line);

        Spot {
            line,
            byte: self.text.char_to_byte(index) - self.text.line_to_byte(line),
            utf16: self.text.char_to_utf16_cu(index) - self.text.char_to_utf16_cu(first),
            chars: index - first,
        }
    }

    /// Правки по порядку от текста с номером `revision` до нынешнего; `None` - буфер их не
    /// помнит (текст перечитан или правок больше, чем он хранит).
    pub fn changes_since(&self, revision: u64) -> Option<impl Iterator<Item = &Change>> {
        let skip = match revision == self.revision {
            true => self.changes.len(),
            false => self
                .changes
                .iter()
                .position(|change| change.from == revision)?,
        };

        Some(self.changes.iter().skip(skip))
    }

    /// Правки от текста с номером `revision` до нынешнего одной правкой: от первого
    /// затронутого места до последнего. `None` - правок нет, буфер их не помнит или их больше
    /// `most`.
    pub fn joined_since(&self, revision: u64, most: usize) -> Option<Change> {
        joined(self.changes_since(revision)?, most)
    }

    /// Номер текста: меняется с каждой правкой, в том числе с каждой набранной буквой, и не
    /// повторяется. В отличие от состояния редактора не возвращается при отмене правки.
    pub fn revision(&self) -> u64 {
        self.revision
    }
}

/// Правки `changes` по порядку одной правкой: от первого затронутого места до последнего.
/// `None` - правок нет или их больше `most`.
pub fn joined<'a>(changes: impl IntoIterator<Item = &'a Change>, most: usize) -> Option<Change> {
    let mut changes = changes.into_iter();
    let mut joined = *changes.next()?;
    for (count, change) in (2..).zip(changes) {
        if count > most {
            return None;
        }
        joined = join(joined, change);
    }

    Some(joined)
}

/// Порядок мест в тексте.
fn key(spot: Spot) -> (usize, usize) {
    (spot.line, spot.chars)
}

/// Место `at` не раньше `from` после сдвига, переносящего `from` в `to`: строки ниже -
/// на разницу строк, остаток строки `from` - вслед за ним.
fn shift_spot(at: Spot, from: Spot, to: Spot) -> Spot {
    match at.line == from.line {
        true => Spot {
            line: to.line,
            byte: at.byte - from.byte + to.byte,
            utf16: at.utf16 - from.utf16 + to.utf16,
            chars: at.chars - from.chars + to.chars,
        },
        false => Spot {
            line: at.line - from.line + to.line,
            ..at
        },
    }
}

/// Сведённая правка `joined` (от исходного текста до текста перед `next`) и следующая за ней
/// `next` - одной правкой от исходного текста до текста после `next`.
fn join(joined: Change, next: &Change) -> Change {
    let start = match key(next.start) < key(joined.start) {
        true => next.start,
        false => joined.start,
    };
    let (old_end, new_end) = match key(next.old_end) <= key(joined.new_end) {
        true => (
            joined.old_end,
            shift_spot(joined.new_end, next.old_end, next.new_end),
        ),
        false => (
            shift_spot(next.old_end, joined.new_end, joined.old_end),
            next.new_end,
        ),
    };

    Change {
        from: joined.from,
        start,
        old_end,
        new_end,
    }
}

fn longest<'a>(lines: impl Iterator<Item = RopeSlice<'a>>) -> usize {
    lines.map(|line| line.len_chars()).max().unwrap_or(0)
}

/// Сводка: файл, номер текста, кодировка, текст ли; сам текст не печатается.
impl std::fmt::Debug for Buffer {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Buffer")
            .field("path", &self.path)
            .field("revision", &self.revision)
            .field("encoding", &self.encoding)
            .field("supported", &self.supported)
            .finish_non_exhaustive()
    }
}

/// Снимок текста: читается вне UI-потока, пока редактор правит свой текст дальше. Копия -
/// клон `Rope`, без копирования текста.
#[derive(Clone)]
pub struct Snapshot {
    pub(crate) path: PathBuf,
    pub(crate) text: Rope,
    pub(crate) encoding: Encoding,
    revision: u64,
}

/// Сводка: файл, номер текста, кодировка; сам текст не печатается.
impl std::fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Snapshot")
            .field("path", &self.path)
            .field("revision", &self.revision)
            .field("encoding", &self.encoding)
            .finish_non_exhaustive()
    }
}

impl Snapshot {
    /// Номер текста снимка, см. `Buffer::revision`.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Пишет текст в кодировке файла; знак, которого в ней нет, - ошибка, см.
    /// `unencodable`.
    pub fn write_to(&self, mut writer: impl io::Write) -> io::Result<()> {
        self.encoding.write(self.text.chunks(), &mut writer)
    }

    /// Первый знак текста, которого нет в кодировке файла: такой текст в ней не записать.
    pub fn unencodable(&self) -> Option<char> {
        self.encoding.unencodable(self.text.chunks())
    }

    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// Размер текста в байтах.
    pub fn len_bytes(&self) -> usize {
        self.text.len_bytes()
    }

    /// Число строк, как `Buffer::line_count`.
    pub fn line_count(&self) -> usize {
        self.text.len_lines()
    }

    pub fn text(&self) -> String {
        self.text.to_string()
    }

    /// Строка `index` без перевода строки; строки нет - пусто.
    pub fn line(&self, index: usize) -> String {
        let Some(line) = self.text.get_line(index) else {
            return String::new();
        };

        line.to_string().trim_end_matches(['\n', '\r']).to_owned()
    }

    /// Границы слова у символа `column` строки `index`, как `Buffer::word_at`; строки нет -
    /// `None`.
    pub fn word_at(&self, index: usize, column: usize) -> Option<(usize, usize)> {
        word_in(trimmed(self.text.get_line(index)?), column)
    }

    /// Текст от места `start` до места `end`.
    pub fn between(&self, start: Spot, end: Spot) -> String {
        let at = |spot: Spot| self.text.line_to_char(spot.line) + spot.chars;

        self.text.slice(at(start)..at(end)).to_string()
    }
}

/// Строка `line` без перевода строки.
fn trimmed(line: RopeSlice<'_>) -> RopeSlice<'_> {
    let mut len = line.len_chars();
    while len > 0 && matches!(line.char(len - 1), '\n' | '\r') {
        len -= 1;
    }

    line.slice(..len)
}

/// Границы слова (`is_word`) строки `line` у символа `column`: первый символ и следующий за
/// последним; `None` - символ не из слова.
fn word_in(line: RopeSlice<'_>, column: usize) -> Option<(usize, usize)> {
    if column >= line.len_chars() {
        return None;
    }
    let after = line
        .chars_at(column)
        .take_while(|&sign| is_word(sign))
        .count();
    let mut back = line.chars_at(column);
    let before = std::iter::from_fn(|| back.prev())
        .take_while(|&sign| is_word(sign))
        .count();

    (after > 0).then_some((column - before, column + after))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cursor {
    pub line: usize,
    /// Число символов строки слева от курсора.
    pub column: usize,
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn buffer(name: &str, content: &str) -> Buffer {
        let path = std::env::temp_dir().join(format!("pepe-core-{}-{name}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        let buffer = Buffer::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        buffer
    }

    #[test]
    fn line_is_compared_with_its_prefix() {
        let buffer = buffer("prefix", "привет мир\r\nвторая");

        assert!(buffer.line_is(0, 0..6, "привет"));
        assert!(buffer.line_is(0, 0..99, "привет мир"));
        assert!(buffer.line_is(0, 7..99, "мир"));
        assert!(!buffer.line_is(0, 0..6, "привет "));
        assert!(!buffer.line_is(0, 0..99, "привет"));
        assert!(buffer.line_is(0, 50..99, ""));
        assert_eq!(buffer.line(0, 3..8), "вет м");
        assert_eq!(buffer.line_chunks(1).collect::<String>().chars().count(), 6);
        assert!(buffer.line_is(1, 0..0, ""));
    }

    #[test]
    fn snapshot_holds_the_text_as_it_was_taken() {
        let mut buffer = buffer("snapshot", "раз\r\nдва");
        let snapshot = buffer.snapshot();
        buffer.replace(0..0, "!");
        let mut written = Vec::new();
        snapshot.write_to(&mut written).unwrap();

        assert_eq!(written, "раз\r\nдва".as_bytes());
        assert_eq!(snapshot.path(), buffer.path());
        assert_eq!(
            (snapshot.line(0), snapshot.line(1)),
            ("раз".into(), "два".into())
        );
        assert_eq!(snapshot.line(5), "");
    }

    #[test]
    fn line_byte_counts_the_bytes_before_a_column() {
        let buffer = buffer("bytes", "аб\tc\r\nd");

        assert_eq!(buffer.len_bytes(), 9);
        assert_eq!(buffer.line_byte(0, 0), 0);
        assert_eq!(buffer.line_byte(0, 2), 4);
        assert_eq!(buffer.line_byte(0, 99), 6);
        assert_eq!(buffer.line_byte(1, 1), 1);
        assert_eq!(buffer.line_utf16(0, 2), 2);
    }

    #[test]
    fn same_text_compares_signs_and_line_break() {
        let one = buffer("same-a", "a\nb\n");
        assert!(one.same_text(&buffer("same-b", "a\nb\n")));
        assert!(!one.same_text(&buffer("same-c", "a\nc\n")));
        assert!(!one.same_text(&buffer("same-d", "a\r\nb\r\n")));
    }

    #[test]
    fn word_at_finds_the_word_around_a_sign() {
        let buffer = buffer("word", "let $имя_1 = a.b;\n");
        assert_eq!(buffer.word_at(0, 6), Some((5, 10)));
        assert_eq!(buffer.word_at(0, 5), Some((5, 10)));
        assert_eq!(buffer.word_at(0, 4), None);
        assert_eq!(buffer.word_at(0, 13), Some((13, 14)));
        assert_eq!(buffer.word_at(0, 99), None);
    }

    fn lines(name: &str, content: &str) -> Vec<String> {
        let buffer = buffer(name, content);

        (0..buffer.line_count())
            .map(|index| buffer.line(index, 0..5).into_owned())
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
    fn file_over_the_limit_is_an_error() {
        let path = std::env::temp_dir().join(format!("pepe-core-{}-large", std::process::id()));
        std::fs::write(&path, "0123456789").unwrap();
        let (over, fits) = (Buffer::read(&path, None, 9), Buffer::read(&path, None, 10));
        std::fs::remove_file(&path).unwrap();

        assert_eq!(
            over.err().map(|error| error.kind()),
            Some(io::ErrorKind::FileTooLarge)
        );
        assert!(fits.is_ok());
    }

    #[test]
    fn missing_file_is_an_error() {
        assert!(Buffer::open(Path::new("/nonexistent/pepe")).is_err());
    }

    /// Буфер файла с байтами `bytes`.
    fn of_bytes(name: &str, bytes: &[u8]) -> Buffer {
        let path = std::env::temp_dir().join(format!("pepe-core-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let buffer = Buffer::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        buffer
    }

    fn written(snapshot: &Snapshot) -> Vec<u8> {
        let mut bytes = Vec::new();
        snapshot.write_to(&mut bytes).unwrap();

        bytes
    }

    #[test]
    fn cp1251_and_utf16_with_a_mark_are_written_back_byte_for_byte() {
        // "Привет, мир\r\nвторая" в windows-1251.
        let mut cp1251 = b"\xcf\xf0\xe8\xe2\xe5\xf2, \xec\xe8\xf0\r\n".to_vec();
        cp1251.extend(b"\xe2\xf2\xee\xf0\xe0\xff");
        let mut utf16 = vec![0xff, 0xfe];
        utf16.extend("Привет\nмир".encode_utf16().flat_map(u16::to_le_bytes));
        for (name, bytes, encoding) in [
            ("cp1251", cp1251, "windows-1251"),
            ("utf16", utf16, "UTF-16LE BOM"),
        ] {
            let buffer = of_bytes(name, &bytes);
            assert!(buffer.is_supported());
            assert_eq!(buffer.encoding().name(), encoding);
            assert_eq!(buffer.line(0, 0..6), "Привет");
            assert_eq!(written(&buffer.snapshot()), bytes, "{name}");
        }
    }

    #[test]
    fn edit_in_cp1251_is_written_in_cp1251_and_a_sign_outside_it_is_found() {
        let cp1251 = Encoding::named("windows-1251").unwrap();
        let text = "Съешь же ещё этих мягких французских булок";
        let mut bytes = Vec::new();
        cp1251.write([text].into_iter(), &mut bytes).unwrap();
        let mut buffer = of_bytes("cp1251-edit", &bytes);
        assert_eq!(buffer.encoding(), cp1251);
        buffer.replace(0..0, "я");
        assert_eq!(
            written(&buffer.snapshot()),
            [&[0xff], bytes.as_slice()].concat()
        );
        assert_eq!(buffer.snapshot().unencodable(), None);
        buffer.replace(0..0, "✓");
        assert_eq!(buffer.snapshot().unencodable(), Some('✓'));
        assert!(buffer.snapshot().write_to(Vec::new()).is_err());
    }

    #[test]
    fn joined_change_turns_the_old_text_into_the_new() {
        let start = "привет 😀 мир\r\nвторая\r\nтретья\r\n";
        // Правки в символах: до, внутри, после и поперёк уже изменённого, со строками.
        let edits: [(usize, usize, &str); 7] = [
            (8, 8, "x"),
            (19, 21, "ая\r\nновая"),
            (0, 1, ""),
            (7, 9, "😀😀\r\n"),
            (39, 39, "конец"),
            (3, 31, "ё"),
            (1, 1, "\r\n"),
        ];
        for count in 1..=edits.len() {
            let mut buffer = buffer("joined", start);
            let old = buffer.snapshot();
            for &(from, to, text) in &edits[..count] {
                buffer.replace(from..to, text);
            }
            let joined = buffer.joined_since(old.revision(), 100).unwrap();
            let new = buffer.snapshot();
            let at = |spot: Spot| old.text.line_to_char(spot.line) + spot.chars;
            let mut text = old.text.clone();
            text.remove(at(joined.start)..at(joined.old_end));
            text.insert(at(joined.start), &new.between(joined.start, joined.new_end));
            assert_eq!(text.to_string(), new.text(), "{count}");
            let line = old
                .text
                .line(joined.old_end.line)
                .slice(..joined.old_end.chars);
            assert_eq!(joined.old_end.utf16, line.len_utf16_cu(), "{count}");
            assert_eq!(joined.old_end.byte, line.len_bytes(), "{count}");
        }
        let mut buffer = buffer("joined-most", "a");
        let revision = buffer.revision();
        assert_eq!(buffer.joined_since(revision, 1), None);
        buffer.replace(0..0, "b");
        buffer.replace(0..0, "c");
        assert!(buffer.joined_since(revision, 2).is_some());
        assert_eq!(buffer.joined_since(revision, 1), None);
        assert_eq!(buffer.joined_since(12345, 9), None);
    }

    #[test]
    fn file_that_is_not_text_opens_without_text() {
        let path = std::env::temp_dir().join(format!("pepe-core-{}-binary", std::process::id()));
        std::fs::write(&path, [0x00, 0xff, 0xfe, b'a']).unwrap();
        let buffer = Buffer::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        assert!(!buffer.is_supported());
        assert_eq!((buffer.line_count(), buffer.line_len(0)), (1, 0));
        assert!(self::buffer("text", "а").is_supported());
    }
}
