//! Текст файла: чтение в его кодировке, строки, позиция в тексте (`TextPosition`), замена, снимок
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

use crate::{encoding::FileEncoding, word::is_word};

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
const MAX_CHANGES: usize = 4096;

/// Наибольший файл, читаемый в буфер, в байтах.
pub const MAX_FILE_SIZE: u64 = 256 << 20;

/// Место в тексте для сдвига разобранного: строка и столбец в ней в байтах, в единицах UTF-16
/// и в символах.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditPoint {
    pub line: usize,
    pub byte: usize,
    pub utf16: usize,
    pub chars: usize,
}

/// Правка текста с номером `from`: заменённое от `start` до `old_end` (места в тексте до
/// правки) стало текстом от `start` до `new_end` (места после неё).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextChange {
    pub from: u64,
    pub start: EditPoint,
    pub old_end: EditPoint,
    pub new_end: EditPoint,
}

pub struct Buffer {
    pub(crate) path: PathBuf,
    pub(crate) text: Rope,
    /// Перевод строки файла: им разделяются новые строки.
    pub(crate) line_break: &'static str,
    /// Файл прочитан как текст; иначе текст пуст и не правится.
    pub(crate) supported: bool,
    /// Кодировка, в которой текст пишется на диск.
    pub(crate) encoding: FileEncoding,
    /// Оценка сверху длины самой длинной строки, см. `longest_line`.
    longest: usize,
    /// Номер текста: свой у каждого прочитанного текста и у каждой его правки.
    revision: u64,
    /// Последние правки по порядку.
    changes: VecDeque<TextChange>,
}

impl Buffer {
    /// Читает файл в кодировке, найденной по его байтам (`encoding::decode`).
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::open_in(path, None)
    }

    /// Читает файл в кодировке `wanted`, если байты в ней читаются, иначе - как `open`. Файл,
    /// не похожий на текст, открывается без текста: см. `is_supported`. Больше `MAX_FILE_SIZE` -
    /// `FileTooLarge`.
    pub fn open_in(path: &Path, wanted: Option<FileEncoding>) -> io::Result<Self> {
        Self::read(path, wanted, MAX_FILE_SIZE)
    }

    /// Читает файл не больше `limit` байт: больше - `FileTooLarge`.
    fn read(path: &Path, wanted: Option<FileEncoding>, limit: u64) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let decoded = crate::encoding::decode(&bytes, wanted);
        let supported = decoded.is_some();
        let (text, encoding) = decoded.unwrap_or((String::new(), FileEncoding::UTF8));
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
    pub fn without_text(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            text: Rope::new(),
            line_break: "\n",
            supported: false,
            encoding: FileEncoding::UTF8,
            longest: 0,
            revision: next_revision(),
            changes: VecDeque::new(),
        }
    }

    /// Тот же ли текст и кодировка у снимка `snapshot`.
    pub fn same_as(&self, snapshot: &Snapshot) -> bool {
        self.encoding == snapshot.encoding && self.text == snapshot.text
    }

    pub fn encoding(&self) -> FileEncoding {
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
        without_line_break(self.text.line(index))
    }

    /// Номер символа от начала текста.
    pub(crate) fn index(&self, position: TextPosition) -> usize {
        self.text.line_to_char(position.line) + position.column
    }

    /// Место символа с номером `index`. Номер между `\r` и `\n` одного перевода строки
    /// даёт конец строки перед ним.
    pub(crate) fn position(&self, index: usize) -> TextPosition {
        let line = self.text.char_to_line(index);
        let column = index - self.text.line_to_char(line);

        TextPosition {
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
        let (start, old_end) = (self.edit_point(range.start), self.edit_point(range.end));
        self.text.remove(range.clone());
        self.text.insert(range.start, text);
        let end = range.start + text.chars().count();
        let first = self.text.char_to_line(range.start);
        let last = self.text.char_to_line(end);
        let touched = self.text.lines_at(first).take(last - first + 1);
        self.longest = self.longest.max(longest(touched));
        let new_end = self.edit_point(end);
        let from = std::mem::replace(&mut self.revision, next_revision());
        if self.changes.len() == MAX_CHANGES {
            self.changes.pop_front();
        }
        (self.changes).push_back(TextChange {
            from,
            start,
            old_end,
            new_end,
        });
    }

    fn edit_point(&self, index: usize) -> EditPoint {
        let line = self.text.char_to_line(index);
        let first = self.text.line_to_char(line);

        EditPoint {
            line,
            byte: self.text.char_to_byte(index) - self.text.line_to_byte(line),
            utf16: self.text.char_to_utf16_cu(index) - self.text.char_to_utf16_cu(first),
            chars: index - first,
        }
    }

    /// Правки по порядку от текста с номером `revision` до нынешнего; `None` - буфер их не
    /// помнит (текст перечитан или правок больше, чем он хранит).
    pub fn changes_since(&self, revision: u64) -> Option<impl Iterator<Item = &TextChange>> {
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
    pub fn combined_change_since(&self, revision: u64, most: usize) -> Option<TextChange> {
        merge_changes(self.changes_since(revision)?, most)
    }

    /// Номер текста: меняется с каждой правкой, в том числе с каждой набранной буквой, и не
    /// повторяется. В отличие от состояния редактора не возвращается при отмене правки.
    pub fn revision(&self) -> u64 {
        self.revision
    }
}

/// Правки `changes` по порядку одной правкой: от первого затронутого места до последнего.
/// `None` - правок нет или их больше `most`.
pub fn merge_changes<'a>(
    changes: impl IntoIterator<Item = &'a TextChange>,
    most: usize,
) -> Option<TextChange> {
    let mut changes = changes.into_iter();
    let mut merged = *changes.next()?;
    for (count, change) in (2..).zip(changes) {
        if count > most {
            return None;
        }
        merged = merge_two_changes(merged, change);
    }

    Some(merged)
}

/// Порядок мест в тексте.
fn key(point: EditPoint) -> (usize, usize) {
    (point.line, point.chars)
}

/// Место `at` не раньше `from` после сдвига, переносящего `from` в `to`: строки ниже -
/// на разницу строк, остаток строки `from` - вслед за ним.
fn shift_edit_point(at: EditPoint, from: EditPoint, to: EditPoint) -> EditPoint {
    match at.line == from.line {
        true => EditPoint {
            line: to.line,
            byte: at.byte - from.byte + to.byte,
            utf16: at.utf16 - from.utf16 + to.utf16,
            chars: at.chars - from.chars + to.chars,
        },
        false => EditPoint {
            line: at.line - from.line + to.line,
            ..at
        },
    }
}

/// Сведённая правка `merged` (от исходного текста до текста перед `next`) и следующая за ней
/// `next` - одной правкой от исходного текста до текста после `next`.
fn merge_two_changes(merged: TextChange, next: &TextChange) -> TextChange {
    let start = match key(next.start) < key(merged.start) {
        true => next.start,
        false => merged.start,
    };
    let (old_end, new_end) = match key(next.old_end) <= key(merged.new_end) {
        true => (
            merged.old_end,
            shift_edit_point(merged.new_end, next.old_end, next.new_end),
        ),
        false => (
            shift_edit_point(next.old_end, merged.new_end, merged.old_end),
            next.new_end,
        ),
    };

    TextChange {
        from: merged.from,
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
    pub(crate) encoding: FileEncoding,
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

    /// Пишет текст в кодировке файла; символ, которого в ней нет, - ошибка, см.
    /// `unencodable`.
    pub fn write_to(&self, mut writer: impl io::Write) -> io::Result<()> {
        self.encoding.write(self.text.chunks(), &mut writer)
    }

    /// Первый символ текста, которого нет в кодировке файла: такой текст в ней не записать.
    pub fn unencodable(&self) -> Option<char> {
        self.encoding.unencodable(self.text.chunks())
    }

    pub fn encoding(&self) -> FileEncoding {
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
        word_in(without_line_break(self.text.get_line(index)?), column)
    }

    /// Текст от места `start` до места `end`.
    pub fn between(&self, start: EditPoint, end: EditPoint) -> String {
        let at = |point: EditPoint| self.text.line_to_char(point.line) + point.chars;

        self.text.slice(at(start)..at(end)).to_string()
    }
}

/// Строка `line` без перевода строки.
fn without_line_break(line: RopeSlice<'_>) -> RopeSlice<'_> {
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
pub struct TextPosition {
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
        let cp1251 = FileEncoding::named("windows-1251").unwrap();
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
            let merged = buffer.combined_change_since(old.revision(), 100).unwrap();
            let new = buffer.snapshot();
            let at = |point: EditPoint| old.text.line_to_char(point.line) + point.chars;
            let mut text = old.text.clone();
            text.remove(at(merged.start)..at(merged.old_end));
            text.insert(at(merged.start), &new.between(merged.start, merged.new_end));
            assert_eq!(text.to_string(), new.text(), "{count}");
            let line = old
                .text
                .line(merged.old_end.line)
                .slice(..merged.old_end.chars);
            assert_eq!(merged.old_end.utf16, line.len_utf16_cu(), "{count}");
            assert_eq!(merged.old_end.byte, line.len_bytes(), "{count}");
        }
        let mut buffer = buffer("joined-most", "a");
        let revision = buffer.revision();
        assert_eq!(buffer.combined_change_since(revision, 1), None);
        buffer.replace(0..0, "b");
        buffer.replace(0..0, "c");
        assert!(buffer.combined_change_since(revision, 2).is_some());
        assert_eq!(buffer.combined_change_since(revision, 1), None);
        assert_eq!(buffer.combined_change_since(12345, 9), None);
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
