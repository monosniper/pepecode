//! Текст файла: читается в своей кодировке, отдаёт строки и позиции в тексте (`TextPosition`),
//! правится заменами и отдаёт снимок для записи.

use std::{
    borrow::Cow,
    collections::VecDeque,
    fs::File,
    io::{self, Read},
    ops::{Range, RangeInclusive},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use ropey::{Rope, RopeSlice};

use crate::{
    bidi::{self, Direction, LineOrder},
    cells,
    encoding::FileEncoding,
    word::is_word,
};

static REVISIONS: AtomicU64 = AtomicU64::new(1);

#[cfg(feature = "local-revisions")]
thread_local! {
    static LOCAL_REVISION: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// Нумерует тексты этого потока отдельно, по порядку начиная с `first`: сценарий получает одни и те
/// же номера в каждом прогоне, сколько бы текстов ни открыли другие потоки.
#[cfg(feature = "local-revisions")]
pub fn local_revisions(first: u64) {
    LOCAL_REVISION.set(Some(first));
}

fn next_revision() -> u64 {
    #[cfg(feature = "local-revisions")]
    if let Some(revision) = LOCAL_REVISION.get() {
        LOCAL_REVISION.set(Some(revision + 1));
        return revision;
    }

    REVISIONS.fetch_add(1, Ordering::Relaxed)
}

/// Сколько последних правок помнит буфер для `changes_since`.
const MAX_CHANGES: usize = 4096;

/// Наибольший файл, читаемый в буфер, в байтах.
pub const MAX_FILE_SIZE: u64 = 256 << 20;

/// Место в тексте: строка и столбец в ней в байтах, в единицах UTF-16 и в символах. По нему
/// сдвигается то, что разобрано до правки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditPoint {
    pub line: usize,
    pub byte: usize,
    pub utf16: usize,
    pub chars: usize,
}

/// Правка текста в байтах от его начала: `start..old_end` текста до неё заменено на
/// `start..new_end` текста после неё.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteChange {
    pub start: usize,
    pub old_end: usize,
    pub new_end: usize,
}

/// Правка текста с номером `from`: текст между `start` и `old_end` (места до правки) заменён
/// текстом между `start` и `new_end` (места после неё).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextChange {
    pub from: u64,
    pub start: EditPoint,
    pub old_end: EditPoint,
    pub new_end: EditPoint,
    pub bytes: ByteChange,
}

/// Порядок показа скольких графем самое большее помнят `KnownLines`.
const MAX_ORDERED: usize = 4 << 20;

/// Строка длиннее стольких символов считается длинной: место в ней дорого искать с её начала.
const LONG_LINE_LEN: usize = 4096;

/// Что известно о строках текста.
#[derive(Default)]
struct KnownLines {
    /// Не меньше длины самой длинной строки, см. `longest_line`.
    max_len: usize,
    /// Было ли в тексте письмо справа налево. Как и длина самой длинной строки, обратно не
    /// сбрасывается: в большинстве файлов его нет, и строки на него не просматриваются.
    has_right_to_left: bool,
    /// Номера длинных строк по порядку, в которых каждый символ занимает одну ячейку: номер символа
    /// в них равен номеру ячейки. Правка может забыть такую строку, но лишней здесь не бывает.
    single_cell_lines: Vec<usize>,
    /// Порядок показа строк, которые спрашивали последними, с номерами строк.
    orders: Mutex<Vec<(usize, Arc<LineOrder>)>>,
}

impl KnownLines {
    fn order(&self, line: usize, tab_width: usize) -> Option<Arc<LineOrder>> {
        let mut orders = self.orders.lock().unwrap_or_else(PoisonError::into_inner);
        let index =
            (orders.iter()).position(|(it, order)| *it == line && order.tab_width == tab_width)?;
        orders[index..].rotate_left(1);

        orders.last().map(|(_, order)| Arc::clone(order))
    }

    fn remember_order(&self, line: usize, order: Arc<LineOrder>) {
        let mut orders = self.orders.lock().unwrap_or_else(PoisonError::into_inner);
        orders.retain(|(it, _)| *it != line);
        orders.push((line, order));
        let mut total = 0;
        let fitting_count = (orders.iter().rev())
            .take_while(|(_, order)| {
                total += order.placed_graphemes.len();

                total <= MAX_ORDERED
            })
            .count();
        let excess_count = orders.len() - fitting_count.max(1);
        orders.drain(..excess_count);
    }

    /// Забывает порядок и ячейки правленых строк `edited_range`, на месте которых стало
    /// `added_count` плюс одна, и сдвигает номера следующих.
    fn follow_edit(&mut self, edited_range: RangeInclusive<usize>, added_count: usize) {
        let shift_line = |line: &mut usize| {
            if *line > *edited_range.end() {
                *line = *line - edited_range.end() + edited_range.start() + added_count;
            }
        };
        self.single_cell_lines.retain_mut(|line| {
            let is_kept = !edited_range.contains(line);
            shift_line(line);

            is_kept
        });
        let orders = self
            .orders
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        orders.retain_mut(|(line, _)| {
            let is_kept = !edited_range.contains(line);
            shift_line(line);

            is_kept
        });
    }
}

pub struct Buffer {
    pub(crate) path: PathBuf,
    pub(crate) text: Rope,
    /// Перевод строки файла: им разделяются новые строки.
    pub(crate) line_break: &'static str,
    /// Файл прочитан как текст; иначе текст не правится и пуст, если это не указатель.
    pub(crate) is_supported: bool,
    /// На диске вместо содержимого лежит указатель на него, и текст - это указатель.
    is_pointer: bool,
    /// Кодировка, в которой текст пишется на диск.
    pub(crate) encoding: FileEncoding,
    known_lines: Box<KnownLines>,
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

    /// Читает файл в кодировке `requested_encoding`, если байты в ней читаются, иначе - как `open`.
    /// Файл, не похожий на текст, открывается без текста: см. `is_supported`. Если файл больше
    /// `MAX_FILE_SIZE`, возвращает ошибку `FileTooLarge`.
    pub fn open_in(path: &Path, requested_encoding: Option<FileEncoding>) -> io::Result<Self> {
        Self::read(path, requested_encoding, MAX_FILE_SIZE)
    }

    /// Как `open_in`, но наибольший размер файла - `limit` байт.
    fn read(path: &Path, requested_encoding: Option<FileEncoding>, limit: u64) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(io::ErrorKind::FileTooLarge.into());
        }

        Ok(Self::decoded(path, &bytes, requested_encoding))
    }

    /// Содержимое `bytes` файла `path`, прочитанное, как в `open_in`.
    pub fn decoded(path: &Path, bytes: &[u8], requested_encoding: Option<FileEncoding>) -> Self {
        let decoded = crate::encoding::decode(bytes, requested_encoding);
        let is_supported = decoded.is_some();
        let (content, encoding) = decoded.unwrap_or((String::new(), FileEncoding::UTF8));

        Self {
            is_supported,
            ..Self::with_text(path, Rope::from_str(&content), encoding)
        }
    }

    /// Текст снимка `snapshot`, который можно править. Символы, которых нет в его кодировке, на
    /// месте.
    pub fn of_snapshot(snapshot: &Snapshot) -> Self {
        Self {
            is_supported: !snapshot.is_pointer,
            is_pointer: snapshot.is_pointer,
            ..Self::with_text(&snapshot.path, snapshot.text.clone(), snapshot.encoding)
        }
    }

    fn with_text(path: &Path, text: Rope, encoding: FileEncoding) -> Self {
        let first_line = text.line(0);
        let char_from_end = |distance: usize| {
            first_line
                .len_chars()
                .checked_sub(distance)
                .map(|index| first_line.char(index))
        };
        let line_break = match (char_from_end(2), char_from_end(1)) {
            (Some('\r'), Some('\n')) => "\r\n",
            (_, Some('\r')) => "\r",
            _ => "\n",
        };

        Self {
            path: path.to_owned(),
            known_lines: Box::new(KnownLines {
                max_len: max_len(text.lines()),
                has_right_to_left: text.chunks().any(bidi::has_right_to_left),
                single_cell_lines: (text.lines().enumerate())
                    .filter(|(_, line)| line.len_chars() > LONG_LINE_LEN)
                    .filter(|(_, line)| is_single_cell(without_line_break(*line)))
                    .map(|(index, _)| index)
                    .collect(),
                ..KnownLines::default()
            }),
            revision: next_revision(),
            text,
            line_break,
            is_supported: true,
            is_pointer: false,
            encoding,
            changes: VecDeque::new(),
        }
    }

    /// Файл, текст которого не читается: его показывает не редактор (картинка, PDF, архив).
    pub fn without_text(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            text: Rope::new(),
            line_break: "\n",
            is_supported: false,
            is_pointer: false,
            encoding: FileEncoding::UTF8,
            known_lines: Box::default(),
            revision: next_revision(),
            changes: VecDeque::new(),
        }
    }

    /// Файл, содержимое которого лежит не на диске: вместо него там указатель с текстом `pointer`.
    pub fn with_pointer(path: &Path, pointer: &str) -> Self {
        Self {
            is_supported: false,
            is_pointer: true,
            ..Self::decoded(path, pointer.as_bytes(), None)
        }
    }

    /// Пустой текст файла `path`, который не прочитан: его можно править и записать.
    pub fn empty(path: &Path) -> Self {
        Self {
            is_supported: true,
            ..Self::without_text(path)
        }
    }

    pub fn same_as(&self, snapshot: &Snapshot) -> bool {
        self.encoding == snapshot.encoding
            && self.text == snapshot.text
            && self.is_pointer == snapshot.is_pointer
    }

    /// Лежит ли на диске вместо содержимого указатель на него.
    pub fn is_pointer(&self) -> bool {
        self.is_pointer
    }

    pub fn encoding(&self) -> FileEncoding {
        self.encoding
    }

    /// Прочитан ли файл как текст. Текст неподдерживаемого файла пуст и не правится,
    /// поэтому на диск такой файл не записывается.
    pub fn is_supported(&self) -> bool {
        self.is_supported
    }

    /// Длина самой длинной строки в символах. Это оценка сверху: считается вместе с переводом
    /// строки и не уменьшается, когда правка укорачивает самую длинную строку. Точный пересчёт
    /// стоил бы прохода по файлу.
    pub fn longest_line(&self) -> usize {
        self.known_lines.max_len
    }

    /// Направление строки `line`, если в ней есть письмо справа налево и её порядок показа отличается
    /// от порядка символов.
    pub(crate) fn line_direction(&self, line: usize) -> Option<Direction> {
        if !self.known_lines.has_right_to_left {
            return None;
        }
        let content = self.content(line);

        (content.chunks().any(bidi::has_right_to_left)).then(|| bidi::direction(content.chars()))
    }

    /// Места знаков строки `line`, если её порядок показа отличается от порядка символов.
    /// Посчитанное помнится, пока строку не правили.
    pub(crate) fn line_order(&self, line: usize, tab_width: usize) -> Option<Arc<LineOrder>> {
        if !self.known_lines.has_right_to_left {
            return None;
        }
        if let Some(order) = self.known_lines.order(line, tab_width) {
            return Some(order);
        }
        let direction = self.line_direction(line)?;
        let text = Arc::from(self.line(line, 0..usize::MAX));
        let order = Arc::new(LineOrder::new(text, tab_width, direction));
        self.known_lines.remember_order(line, Arc::clone(&order));

        Some(order)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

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
            is_pointer: self.is_pointer,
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

    /// Как `cells::column_at_cell`, но для строки `index`. Длинную строку, в которой каждый символ
    /// занимает одну ячейку, не просматривает: видимая часть строк ищется на каждый кадр.
    pub fn column_at_cell(&self, index: usize, cell: usize, tab_width: usize) -> (usize, usize) {
        if self
            .known_lines
            .single_cell_lines
            .binary_search(&index)
            .is_ok()
        {
            let column = cell.min(self.line_len(index));

            return (column, column);
        }

        cells::column_at_cell(self.line_chunks(index), cell, tab_width)
    }

    /// Занимает ли каждый символ строки `index` одну ячейку. О длинной строке отвечает по
    /// `KnownLines`.
    fn is_single_cell_line(&self, index: usize) -> bool {
        let content = self.content(index);

        match content.len_chars() > LONG_LINE_LEN {
            true => (self.known_lines.single_cell_lines)
                .binary_search(&index)
                .is_ok(),
            false => is_single_cell(content),
        }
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

    /// Место символа с номером `index`. Если символ стоит внутри перевода строки `\r\n`, это конец
    /// строки перед ним.
    pub(crate) fn position(&self, index: usize) -> TextPosition {
        let line = self.text.char_to_line(index);
        let column = index - self.text.line_to_char(line);

        TextPosition {
            line,
            column: column.min(self.content(line).len_chars()),
        }
    }

    /// Даёт тексту новый номер, когда его начинают показывать: он прочитан в другом потоке, и его
    /// номер мог отстать от правок прежнего текста.
    pub(crate) fn renumber(&mut self) {
        self.revision = next_revision();
    }

    /// Заменяет символы `range` на `text`.
    pub(crate) fn replace(&mut self, range: Range<usize>, text: &str) {
        let (start, old_end) = (self.edit_point(range.start), self.edit_point(range.end));
        let start_byte = self.text.char_to_byte(range.start);
        let bytes = ByteChange {
            start: start_byte,
            old_end: self.text.char_to_byte(range.end),
            new_end: start_byte + text.len(),
        };
        // Правка собирает строки из начала первой, вставленного и конца последней.
        let has_single_cells = [start.line, old_end.line]
            .into_iter()
            .all(|line| self.is_single_cell_line(line))
            && (text.split(['\n', '\r'])).all(|line| cells::count_single_cells(line).is_some());
        self.text.remove(range.clone());
        self.text.insert(range.start, text);
        let new_end_index = range.start + text.chars().count();
        let first_line = self.text.char_to_line(range.start);
        let last_line = self.text.char_to_line(new_end_index);
        let edited_lines = self
            .text
            .lines_at(first_line)
            .take(last_line - first_line + 1);
        self.known_lines.max_len = self.known_lines.max_len.max(max_len(edited_lines));
        self.known_lines.has_right_to_left |= bidi::has_right_to_left(text);
        (self.known_lines).follow_edit(start.line..=old_end.line, last_line - first_line);
        if has_single_cells {
            let long_lines: Vec<usize> = (first_line..=last_line)
                .filter(|&line| self.line_len(line) > LONG_LINE_LEN)
                .collect();
            let known_lines = &mut self.known_lines.single_cell_lines;
            let position = known_lines.partition_point(|&line| line < first_line);
            known_lines.splice(position..position, long_lines);
        }
        let new_end = self.edit_point(new_end_index);
        let from = std::mem::replace(&mut self.revision, next_revision());
        if self.changes.len() == MAX_CHANGES {
            self.changes.pop_front();
        }
        (self.changes).push_back(TextChange {
            from,
            start,
            old_end,
            new_end,
            bytes,
        });
    }

    fn edit_point(&self, index: usize) -> EditPoint {
        let line = self.text.char_to_line(index);
        let line_start = self.text.line_to_char(line);

        EditPoint {
            line,
            byte: self.text.char_to_byte(index) - self.text.line_to_byte(line),
            utf16: self.text.char_to_utf16_cu(index) - self.text.char_to_utf16_cu(line_start),
            chars: index - line_start,
        }
    }

    /// Правки по порядку от текста с номером `revision` до нынешнего. `None` - буфер их не помнит:
    /// текст перечитан или правок больше, чем он хранит.
    pub fn changes_since(&self, revision: u64) -> Option<impl Iterator<Item = &TextChange>> {
        let known_count = match revision == self.revision {
            true => self.changes.len(),
            false => self
                .changes
                .iter()
                .position(|change| change.from == revision)?,
        };

        Some(self.changes.iter().skip(known_count))
    }

    /// Правки от текста с номером `revision` до нынешнего, сведённые в одну: от первого затронутого
    /// места до последнего. `None` - правок нет, буфер их не помнит или их больше `max_count`.
    pub fn combined_change_since(&self, revision: u64, max_count: usize) -> Option<TextChange> {
        merge_changes(self.changes_since(revision)?, max_count)
    }

    /// Номер текста: меняется с каждой правкой, в том числе с каждой набранной буквой, и не
    /// повторяется. В отличие от состояния редактора не возвращается при отмене правки.
    pub fn revision(&self) -> u64 {
        self.revision
    }
}

/// Сводит правки `changes`, идущие по порядку, в одну: от первого затронутого места до последнего.
/// `None` - правок нет или их больше `max_count`.
pub fn merge_changes<'a>(
    changes: impl IntoIterator<Item = &'a TextChange>,
    max_count: usize,
) -> Option<TextChange> {
    let mut changes = changes.into_iter();
    let mut merged_change = *changes.next()?;
    for (count, change) in (2..).zip(changes) {
        if count > max_count {
            return None;
        }
        merged_change = merge_two_changes(merged_change, change);
    }

    Some(merged_change)
}

fn key(point: EditPoint) -> (usize, usize) {
    (point.line, point.chars)
}

/// Сдвигает место `point`, которое не раньше `from`, так же, как правка переносит `from` в `to`:
/// строки ниже - на разницу строк, остаток строки `from` - вслед за ним.
fn shift_edit_point(point: EditPoint, from: EditPoint, to: EditPoint) -> EditPoint {
    match point.line == from.line {
        true => EditPoint {
            line: to.line,
            byte: point.byte - from.byte + to.byte,
            utf16: point.utf16 - from.utf16 + to.utf16,
            chars: point.chars - from.chars + to.chars,
        },
        false => EditPoint {
            line: point.line - from.line + to.line,
            ..point
        },
    }
}

/// Сводит в одну правку `merged_change` (от исходного текста до текста перед `next`) и следующую за
/// ней `next`.
fn merge_two_changes(merged_change: TextChange, next: &TextChange) -> TextChange {
    let start = match key(next.start) < key(merged_change.start) {
        true => next.start,
        false => merged_change.start,
    };
    let (first, second) = (merged_change.bytes, next.bytes);
    let bytes = ByteChange {
        start: first.start.min(second.start),
        old_end: first.old_end + second.old_end.saturating_sub(first.new_end),
        new_end: second.new_end + first.new_end.saturating_sub(second.old_end),
    };
    let (old_end, new_end) = match key(next.old_end) <= key(merged_change.new_end) {
        true => (
            merged_change.old_end,
            shift_edit_point(merged_change.new_end, next.old_end, next.new_end),
        ),
        false => (
            shift_edit_point(next.old_end, merged_change.new_end, merged_change.old_end),
            next.new_end,
        ),
    };

    TextChange {
        from: merged_change.from,
        start,
        old_end,
        new_end,
        bytes,
    }
}

/// Занимает ли каждый символ строки `content` одну ячейку.
fn is_single_cell(content: RopeSlice) -> bool {
    (content.chunks()).all(|chunk| cells::count_single_cells(chunk).is_some())
}

fn max_len<'a>(lines: impl Iterator<Item = RopeSlice<'a>>) -> usize {
    lines.map(|line| line.len_chars()).max().unwrap_or(0)
}

/// Печатает файл, номер текста, кодировку и прочитан ли он как текст; сам текст не печатается.
impl std::fmt::Debug for Buffer {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Buffer")
            .field("path", &self.path)
            .field("revision", &self.revision)
            .field("encoding", &self.encoding)
            .field("supported", &self.is_supported)
            .finish_non_exhaustive()
    }
}

/// Снимок текста: его читают вне UI-потока, пока редактор правит свой текст дальше. Снимок делает
/// клон `Rope`, текст при этом не копируется.
#[derive(Clone)]
pub struct Snapshot {
    pub(crate) path: PathBuf,
    pub(crate) text: Rope,
    pub(crate) encoding: FileEncoding,
    is_pointer: bool,
    revision: u64,
}

/// Печатает файл, номер текста и кодировку; сам текст не печатается.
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

    /// Лежит ли на диске вместо содержимого указатель на него: тогда текст - это указатель.
    pub fn is_pointer(&self) -> bool {
        self.is_pointer
    }

    /// Тот же текст под другим путём: так он пишется в новый файл.
    pub fn with_path(&self, path: PathBuf) -> Snapshot {
        Snapshot {
            path,
            ..self.clone()
        }
    }

    /// Пишет текст в кодировке файла. Если в ней нет какого-то символа, возвращает ошибку, см.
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

    /// Куски текста, занимающего байты `range`, по порядку.
    pub fn byte_chunks(&self, range: Range<usize>) -> impl Iterator<Item = &str> {
        self.text.byte_slice(range).chunks()
    }

    /// Строка, в которой лежит байт `byte`, и его место в ней.
    pub fn line_of_byte(&self, byte: usize) -> (usize, usize) {
        let line = self.text.byte_to_line(byte);

        (line, byte - self.text.line_to_byte(line))
    }

    /// Строка `index` без перевода строки, пустая, если такой строки нет.
    pub fn line(&self, index: usize) -> String {
        let Some(line) = self.text.get_line(index) else {
            return String::new();
        };

        without_line_break(line).to_string()
    }

    /// Строки текста по порядку вместе с переводами. Копируются только те, что лежат в памяти
    /// несколькими кусками.
    pub fn lines(&self) -> impl Iterator<Item = Cow<'_, str>> {
        self.text.lines().map(Cow::from)
    }

    /// Начало строки до места `position`. Остаток строки не читается.
    pub fn line_before(&self, position: TextPosition) -> String {
        let Some(line) = self.text.get_line(position.line) else {
            return String::new();
        };
        let line = without_line_break(line);

        line.slice(..position.column.min(line.len_chars()))
            .to_string()
    }

    /// Текст строк `range` вместе с переводами строк, но не больше `max_len` символов: лишние строки
    /// отбрасываются целиком с начала, если `keeps_end`, иначе с конца. Строк за концом текста нет.
    /// Много строк подряд так читаются намного быстрее, чем по одной.
    pub fn text_of_lines(&self, range: Range<usize>, max_len: usize, keeps_end: bool) -> String {
        let rope = &self.text;
        let line_start = |line: usize| rope.line_to_char(line.min(rope.len_lines()));
        let (mut start, mut end) = (line_start(range.start), line_start(range.end));
        if end.saturating_sub(start) > max_len {
            match keeps_end {
                true => start = line_start(rope.char_to_line(end - max_len - 1) + 1).min(end),
                false => end = line_start(rope.char_to_line(start + max_len)).max(start),
            }
        }

        rope.slice(start..end.max(start)).to_string()
    }

    /// Границы слова у символа `column` строки `index`, как `Buffer::word_at`; `None`, если такой
    /// строки нет.
    pub fn word_at(&self, index: usize, column: usize) -> Option<(usize, usize)> {
        word_in(without_line_break(self.text.get_line(index)?), column)
    }

    /// Текст от места `start` до места `end`, которое не раньше. Паникует, если таких мест в тексте
    /// нет.
    pub fn between(&self, start: EditPoint, end: EditPoint) -> String {
        let char_index = |point: EditPoint| self.text.line_to_char(point.line) + point.chars;

        self.text
            .slice(char_index(start)..char_index(end))
            .to_string()
    }
}

pub(crate) fn without_line_break(line: RopeSlice<'_>) -> RopeSlice<'_> {
    let mut len = line.len_chars();
    while len > 0 && matches!(line.char(len - 1), '\n' | '\r') {
        len -= 1;
    }

    line.slice(..len)
}

/// Границы слова (`is_word`) строки `line` у символа `column`: первый символ и следующий за
/// последним. `None` - символ не входит в слово.
fn word_in(line: RopeSlice<'_>, column: usize) -> Option<(usize, usize)> {
    if column >= line.len_chars() {
        return None;
    }
    let len_after = line.chars_at(column).take_while(|&ch| is_word(ch)).count();
    if len_after == 0 {
        return None;
    }
    let mut chars_before = line.chars_at(column);
    let len_before = std::iter::from_fn(|| chars_before.prev())
        .take_while(|&ch| is_word(ch))
        .count();

    Some((column - len_before, column + len_after))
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

    /// Буфер файла с байтами `content`.
    pub(crate) fn buffer(name: &str, content: impl AsRef<[u8]>) -> Buffer {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("pepe-core-{}-{number}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, content).unwrap();
        let buffer = Buffer::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        buffer
    }

    #[test]
    fn order_of_a_line_follows_edits_of_the_others() {
        let mut buffer = buffer("orders", "a\nאב\nc");
        let order = |buffer: &Buffer, line| buffer.line_order(line, 4);
        assert!(order(&buffer, 0).is_none());
        let first_order = order(&buffer, 1).unwrap();
        assert!(Arc::ptr_eq(&first_order, &order(&buffer, 1).unwrap()));
        // Строка сдвинулась: порядок прежний и на новом месте.
        buffer.replace(0..1, "b\nb");
        assert!(Arc::ptr_eq(&first_order, &order(&buffer, 2).unwrap()));
        assert!(order(&buffer, 1).is_none());
        buffer.replace(0..2, "");
        assert!(Arc::ptr_eq(&first_order, &order(&buffer, 1).unwrap()));
        // Правка самой строки и другая ширина таба - новый порядок.
        assert_eq!(buffer.line_order(1, 8).unwrap().tab_width, 8);
        buffer.replace(2..2, "ג");
        assert_eq!(&*order(&buffer, 1).unwrap().text, "גאב");
        // Письмо справа налево появилось правкой.
        let end = buffer.text.len_chars();
        buffer.replace(end..end, "ד");
        assert_eq!(order(&buffer, 2).unwrap().placed_graphemes.len(), 2);
    }

    #[test]
    fn orders_of_long_lines_do_not_grow_without_bound() {
        let line = "א".repeat(MAX_ORDERED / 4);
        let buffer = buffer("bounded", vec![line; 6].join("\n"));
        for line in 0..6 {
            buffer.line_order(line, 4).unwrap();
            let orders = buffer.known_lines.orders.lock().unwrap();
            let total: usize = orders
                .iter()
                .map(|(_, order)| order.placed_graphemes.len())
                .sum();
            assert!(total <= MAX_ORDERED && orders.last().unwrap().0 == line);
        }
    }

    #[test]
    fn snapshot_holds_the_text_as_it_was_taken() {
        let mut buffer = buffer("snapshot", "раз\r\nдва");
        let snapshot = buffer.snapshot();
        buffer.replace(0..0, "!");
        let mut written_bytes = Vec::new();
        snapshot.write_to(&mut written_bytes).unwrap();

        assert_eq!(written_bytes, "раз\r\nдва".as_bytes());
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
        let (too_large, allowed) = (Buffer::read(&path, None, 9), Buffer::read(&path, None, 10));
        std::fs::remove_file(&path).unwrap();

        assert_eq!(
            too_large.err().map(|error| error.kind()),
            Some(io::ErrorKind::FileTooLarge)
        );
        assert!(allowed.is_ok());
    }

    #[test]
    fn missing_file_is_an_error() {
        assert!(Buffer::open(Path::new("/nonexistent/pepe")).is_err());
    }

    fn written_bytes(snapshot: &Snapshot) -> Vec<u8> {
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
            let buffer = buffer(name, &bytes);
            assert!(buffer.is_supported());
            assert_eq!(buffer.encoding().name(), encoding);
            assert_eq!(buffer.line(0, 0..6), "Привет");
            assert_eq!(written_bytes(&buffer.snapshot()), bytes, "{name}");
        }
    }

    #[test]
    fn edit_in_cp1251_is_written_in_cp1251_and_a_sign_outside_it_is_found() {
        let cp1251 = FileEncoding::named("windows-1251").unwrap();
        let text = "Съешь же ещё этих мягких французских булок";
        let mut bytes = Vec::new();
        cp1251.write([text].into_iter(), &mut bytes).unwrap();
        let mut buffer = buffer("cp1251-edit", &bytes);
        assert_eq!(buffer.encoding(), cp1251);
        buffer.replace(0..0, "я");
        assert_eq!(
            written_bytes(&buffer.snapshot()),
            [&[0xff], bytes.as_slice()].concat()
        );
        assert_eq!(buffer.snapshot().unencodable(), None);
        buffer.replace(0..0, "✓");
        assert_eq!(buffer.snapshot().unencodable(), Some('✓'));
        assert!(buffer.snapshot().write_to(Vec::new()).is_err());
    }

    #[test]
    fn joined_change_turns_the_old_text_into_the_new() {
        let initial_text = "привет 😀 мир\r\nвторая\r\nтретья\r\n";
        // Правки в символах: до уже изменённого, внутри него, после и поперёк, в том числе с
        // переводами строки.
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
            let mut buffer = buffer("joined", initial_text);
            let old_snapshot = buffer.snapshot();
            for &(from, to, replacement) in &edits[..count] {
                buffer.replace(from..to, replacement);
            }
            let merged_change = buffer
                .combined_change_since(old_snapshot.revision(), 100)
                .unwrap();
            let new_snapshot = buffer.snapshot();
            let old_index =
                |point: EditPoint| old_snapshot.text.line_to_char(point.line) + point.chars;
            let mut result = old_snapshot.text.clone();
            result.remove(old_index(merged_change.start)..old_index(merged_change.old_end));
            result.insert(
                old_index(merged_change.start),
                &new_snapshot.between(merged_change.start, merged_change.new_end),
            );
            assert_eq!(result.to_string(), new_snapshot.text(), "{count}");
            let line_before_end = old_snapshot
                .text
                .line(merged_change.old_end.line)
                .slice(..merged_change.old_end.chars);
            assert_eq!(
                merged_change.old_end.utf16,
                line_before_end.len_utf16_cu(),
                "{count}"
            );
            assert_eq!(
                merged_change.old_end.byte,
                line_before_end.len_bytes(),
                "{count}"
            );
            let old_bytes = [merged_change.start, merged_change.old_end]
                .map(|point| old_snapshot.text.char_to_byte(old_index(point)));
            let new_end = new_snapshot.text.line_to_byte(merged_change.new_end.line)
                + merged_change.new_end.byte;
            assert_eq!(
                merged_change.bytes,
                ByteChange {
                    start: old_bytes[0],
                    old_end: old_bytes[1],
                    new_end,
                },
                "{count}"
            );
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

    #[test]
    fn lines_that_fit_exactly_are_read_whole() {
        let snapshot = buffer("lines-fit", "ab\ncd\n").snapshot();
        assert_eq!(snapshot.text_of_lines(0..2, 3, true), "cd\n");
        assert_eq!(snapshot.text_of_lines(0..2, 3, false), "ab\n");
        assert_eq!(snapshot.text_of_lines(0..2, 2, true), "");
        assert_eq!(snapshot.text_of_lines(0..2, 5, true), "cd\n");
        assert_eq!(snapshot.text_of_lines(0..2, 6, true), "ab\ncd\n");
    }

    /// Место в длинной строке после любых правок то же, что при её проходе с начала, а строка, где
    /// все символы в одну ячейку, остаётся известной.
    #[test]
    fn place_in_a_long_line_is_known_after_edits() {
        let long = |word: &str| word.repeat(2 * LONG_LINE_LEN / word.chars().count());
        let text = [
            &long("abc где "),
            "short",
            &long("漢 ab"),
            &long("\tx"),
            &long("abc"),
        ]
        .join("\r\n");
        let mut buffer = buffer("long-lines", text);
        let known_lines = |buffer: &Buffer| buffer.known_lines.single_cell_lines.clone();
        assert_eq!(known_lines(&buffer), [0, 4]);
        let start_of = |buffer: &Buffer, line: usize| buffer.text.line_to_char(line);
        let long_letters = long("abc");
        // Строка и столбец начала правки, сколько символов она убирает, вставленное и известные
        // строки после неё.
        let edits: [(usize, usize, usize, &str, &[usize]); 10] = [
            (0, 10, 0, "я", &[0, 4]),
            (0, 10, 1, "\t", &[4]),
            (4, 5, 0, "x\nz", &[5]),
            (5, 4_000, 0, "漢", &[]),
            (1, 2, 0, &long_letters, &[1]),
            (0, 0, 0, "\n\n", &[3]),
            (3, 4_100, 0, "\n", &[3]),
            (3, 4_100, 1, "", &[3]),
            (3, 0, 4_098, "", &[3]),
            (3, 0, 1, "", &[]),
        ];
        for (index, (line, column, removed, inserted, known)) in edits.into_iter().enumerate() {
            let start = start_of(&buffer, line) + column;
            buffer.replace(start..start + removed, inserted);
            assert_eq!(known_lines(&buffer), known, "правка {index}");
            for line in 0..buffer.line_count() {
                for cell in [0, 1, 7, 5_000, usize::MAX] {
                    assert_eq!(
                        buffer.column_at_cell(line, cell, 4),
                        cells::column_at_cell(buffer.line_chunks(line), cell, 4),
                        "правка {index}: {line}, {cell}"
                    );
                }
            }
        }
    }
}
