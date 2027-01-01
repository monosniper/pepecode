//! Перенос длинных строк по ширине области: где рвать строку, с каким отступом её продолжать и как
//! пересчитать разрывы после правок.

use std::{borrow::Cow, collections::BTreeSet, ops::Range, thread};

use ropey::Rope;

use super::{Editor, Inlay, inlays::inlays_on_line};
use crate::buffer::TextPosition;
use crate::{cells, indentation::Indentation};

/// Отступ продолжения строки сверх отступа самой строки, в ячейках.
const CONTINUATION_INDENT: usize = 2;

/// Размер текста в байтах, начиная с которого он большой: все его строки переносит несколько
/// потоков, а по новой ширине - `WrapWork`, по частям такого же размера.
const LARGE_TEXT_SIZE: usize = 1 << 20;
const MAX_THREADS: usize = 4;

/// Номер перенесённой строки и начала её рядов продолжения.
type LineBreaks = (usize, Box<[usize]>);

/// Перенесённые строки при ширине `width` ячеек; ноль - перенос выключен.
#[derive(Default)]
pub(super) struct LineWraps {
    pub(super) width: usize,
    revision: u64,
    /// Перенесённые строки по порядку.
    breaks_by_line: Vec<LineBreaks>,
    /// Число рядов продолжения до каждой из этих строк, последним - число всех.
    extra_rows_before: Vec<usize>,
    /// По ширине `width` перенесены только строки у области просмотра и правленые, а остальные - по
    /// прежней: их считает `WrapWork`.
    is_partial: bool,
    /// Рядов в области просмотра при последней команде `WrapVisible`.
    visible_rows: usize,
    /// Растёт с каждой сменой разрывов: по нему видно, что итог `WrapWork` устарел.
    version: u64,
}

/// Перенос всех строк текста, который считают вне потока окна. Итог принимает
/// `Command::FinishWrap`.
pub struct WrapWork {
    text: Rope,
    inlays: Vec<Inlay>,
    row_cells: (usize, usize),
    stamp: (u64, u64),
}

/// Итог `WrapWork`.
pub struct WrappedLines {
    breaks_by_line: Vec<LineBreaks>,
    extra_rows_before: Vec<usize>,
    /// Номера текста и разрывов, для которых он посчитан.
    stamp: (u64, u64),
}

/// Разрывы не печатаются: их бывают десятки тысяч.
impl std::fmt::Debug for WrappedLines {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("WrappedLines")
            .field("stamp", &self.stamp)
            .finish_non_exhaustive()
    }
}

impl WrapWork {
    /// Считает разрывы всех строк; `None` - по дороге `is_needed` ответил, что они не нужны.
    pub fn run(self, is_needed: impl Fn() -> bool) -> Option<WrappedLines> {
        let (text, line_count) = (&self.text, self.text.len_lines());
        let (mut breaks_by_line, mut start) = (Vec::new(), 0);
        while start < line_count {
            if !is_needed() {
                return None;
            }
            let end_byte = (text.line_to_byte(start) + LARGE_TEXT_SIZE).min(text.len_bytes());
            let end = match end_byte == text.len_bytes() {
                true => line_count,
                false => text.byte_to_line(end_byte).max(start + 1),
            };
            let part = breaks_of_lines(text, &self.inlays, self.row_cells, start..end);
            breaks_by_line.extend(part);
            start = end;
        }

        Some(WrappedLines {
            extra_rows_before: count_extra_rows(&breaks_by_line),
            breaks_by_line,
            stamp: self.stamp,
        })
    }
}

/// Число рядов продолжения до каждой из перенесённых строк, последним - число всех.
fn count_extra_rows(breaks_by_line: &[LineBreaks]) -> Vec<usize> {
    let mut row_count = 0;
    let counts = breaks_by_line.iter().map(|(_, breaks)| {
        row_count += breaks.len();

        row_count
    });

    std::iter::once(0).chain(counts).collect()
}

impl LineWraps {
    /// Начала рядов продолжения строки `line`.
    pub(super) fn breaks(&self, line: usize) -> &[usize] {
        (self
            .breaks_by_line
            .binary_search_by_key(&line, |entry| entry.0))
        .map_or(&[], |index| &self.breaks_by_line[index].1)
    }

    /// Число рядов продолжения у строк до `line`.
    pub(super) fn extra_before(&self, line: usize) -> usize {
        let index = self.breaks_by_line.partition_point(|entry| entry.0 < line);

        self.extra_rows_before.get(index).copied().unwrap_or(0)
    }

    fn recount(&mut self) {
        self.extra_rows_before = count_extra_rows(&self.breaks_by_line);
        self.version += 1;
    }
}

fn is_blank(grapheme: &str) -> bool {
    matches!(grapheme, " " | "\t")
}

/// Отступ рядов продолжения строки `line` в ячейках при ширине `width` и ширине таба `tab_width`: на
/// `CONTINUATION_INDENT` больше отступа самой строки, но не больше половины ширины.
fn continuation_indent(
    line: impl Iterator<Item = char>,
    (width, tab_width): (usize, usize),
) -> usize {
    let line_indent = line
        .take_while(|&ch| matches!(ch, ' ' | '\t'))
        .fold(0, |cell, ch| {
            cells::cell_after(ch.encode_utf8(&mut [0; 4]), cell, tab_width)
        });

    (line_indent + CONTINUATION_INDENT).min(width / 2)
}

/// Дописывает в `out` начала рядов продолжения строки `line` с подсказками `inlays` при ширине
/// `width` ячеек и ширине таба `tab_width`. Ряд рвётся после последнего пробела, который в него
/// поместился, а если пробела нет - на графеме, которая не поместилась. Пробел, не поместившийся в
/// ряд, остаётся в его конце.
fn push_breaks(
    line: &str,
    (width, tab_width): (usize, usize),
    inlays: &[Inlay],
    out: &mut Vec<usize>,
) {
    let indent = || continuation_indent(line.chars(), (width, tab_width));
    if !inlays.is_empty() {
        return cell_breaks(line, (width, indent(), tab_width), inlays, out);
    }
    // Строка, которая заведомо помещается: символ, кроме таба, занимает не больше ячеек, чем в нём
    // байтов. По графемам такую строку проходить не нужно.
    if line.len() * tab_width.max(1) <= width || line.len() <= width && !line.contains('\t') {
        return;
    }
    // В строке из ASCII без табов символ занимает ячейку, и ряд ищется по байтам.
    if line.is_ascii() && !line.contains('\t') {
        return plain_breaks(
            line.as_bytes(),
            |&byte| byte == b' ',
            (width, indent()),
            out,
        );
    }
    // То же с кириллицей, но ряд ищется по символам: деление на графемы на порядок дольше.
    if cells::count_single_cells(line).is_some() {
        let chars: Vec<char> = line.chars().collect();

        return plain_breaks(&chars, |&ch| ch == ' ', (width, indent()), out);
    }
    cell_breaks(line, (width, indent(), tab_width), &[], out);
}

/// Начала рядов продолжения строк `lines` текста; строк в один ряд в ответе нет. Строки сначала
/// копируются подряд: доставать каждую из буфера по номеру дольше, чем считать её разрывы.
fn breaks_of_lines(
    text: &Rope,
    inlays: &[Inlay],
    row_cells: (usize, usize),
    lines: Range<usize>,
) -> Vec<LineBreaks> {
    let chars = text.line_to_char(lines.start)..text.line_to_char(lines.end);
    let mut content = text.slice(chars).to_string();
    if content.contains('\r') {
        content = content.replace("\r\n", "\n").replace('\r', "\n");
    }
    let (mut breaks, mut starts) = (Vec::new(), Vec::new());
    for (line, content) in lines.zip(content.split('\n')) {
        let line_inlays = inlays_on_line(inlays, line);
        push_breaks(content, row_cells, line_inlays, &mut starts);
        if !starts.is_empty() {
            breaks.push((line, starts.as_slice().into()));
            starts.clear();
        }
    }

    breaks
}

/// Начала рядов продолжения всех строк текста. Строки большого текста делятся между потоками.
fn all_breaks(text: &Rope, inlays: &[Inlay], row_cells: (usize, usize)) -> Vec<LineBreaks> {
    let line_count = text.len_lines();
    let thread_count = match text.len_bytes() >= LARGE_TEXT_SIZE {
        true => thread::available_parallelism().map_or(1, |count| count.get().min(MAX_THREADS)),
        false => 1,
    };
    let lines_in_part = line_count.div_ceil(thread_count);
    let mut parts = (0..line_count)
        .step_by(lines_in_part)
        .map(|start| start..(start + lines_in_part).min(line_count));
    let first_part = parts.next().unwrap_or_default();
    thread::scope(|scope| {
        let rest: Vec<_> = parts
            .map(|lines| scope.spawn(move || breaks_of_lines(text, inlays, row_cells, lines)))
            .collect();
        let mut breaks = breaks_of_lines(text, inlays, row_cells, first_part);
        for part in rest {
            match part.join() {
                Ok(part) => breaks.extend(part),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }

        breaks
    })
}

/// Сколько ячеек занимает текст `text` с символа `from` до конца вместе с подсказками `inlays`.
fn measure(text: &str, start: usize, inlays: &[Inlay], tab_width: usize) -> usize {
    let graphemes =
        cells::graphemes(text, 0, tab_width).filter(|grapheme| grapheme.column >= start);

    graphemes.fold(0, |cell, grapheme| {
        let start_cell = cell + inlay_cells(inlays, &grapheme);

        cells::cell_after(grapheme.text, start_cell, tab_width)
    })
}

/// Сколько ячеек занимают подсказки `inlays` перед графемой `grapheme`.
fn inlay_cells(inlays: &[Inlay], grapheme: &cells::Grapheme) -> usize {
    let range = grapheme.column..grapheme.next();
    let preceding_inlays = (inlays.iter()).filter(|inlay| range.contains(&inlay.at.column));

    preceding_inlays.map(Inlay::cells).sum()
}

/// `push_breaks` для строки `text` с табами, широкими символами или подсказками `inlays`: проходит
/// по графемам и меряет ряд в ячейках. Подсказка идёт в один ряд с графемой после неё.
// Таб после подсказки считается от ячейки с её шириной, а рисуется без неё, поэтому ряд с табом
// после подсказки может разойтись с нарисованным на ячейку-другую.
fn cell_breaks(
    text: &str,
    (width, indent, tab_width): (usize, usize, usize),
    inlays: &[Inlay],
    out: &mut Vec<usize>,
) {
    let (mut start, mut cell, mut max_cells) = (0, 0, width.max(1));
    // Последний пробел ряда, за которым можно рвать: место за ним и ячейка за ним. Был ли после
    // него таб. Стоит ли в конце ряда не поместившийся пробел. Начались ли в строке слова.
    let (mut last_space, mut has_tab_after_space, mut has_hanging_space, mut has_words) =
        (None, false, false, false);
    for grapheme in cells::graphemes(text, 0, tab_width) {
        let (column, grapheme_text) = (grapheme.column, grapheme.text);
        if has_hanging_space && !is_blank(grapheme_text) {
            out.push(column);
            (start, cell, max_cells, last_space, has_hanging_space) =
                (column, 0, (width - indent).max(1), None, false);
        }
        let inlay_cells = inlay_cells(inlays, &grapheme);
        cell += inlay_cells;
        loop {
            let end = cells::cell_after(grapheme_text, cell, tab_width);
            if end <= max_cells || column == start {
                cell = end;
                break;
            }
            if is_blank(grapheme_text) {
                (cell, has_hanging_space) = (end, true);
                break;
            }
            let (break_column, break_cell) =
                last_space.take().unwrap_or((column, cell - inlay_cells));
            out.push(break_column);
            (start, max_cells) = (break_column, (width - indent).max(1));
            // Табы после разрыва считаются от начала нового ряда, поэтому он меряется заново.
            cell = match has_tab_after_space {
                true => {
                    let row_text = &text[..grapheme.byte];

                    measure(row_text, break_column, inlays, tab_width) + inlay_cells
                }
                false => cell - break_cell,
            };
        }
        has_words |= !is_blank(grapheme_text);
        has_tab_after_space |= grapheme_text == "\t";
        if is_blank(grapheme_text) && has_words && !has_hanging_space {
            (last_space, has_tab_after_space) = (Some((grapheme.next(), cell)), false);
        }
    }
}

/// `push_breaks` для строки без табов, в которой символ занимает одну ячейку. `text` - её символы
/// или байты, `is_space` отличает пробел.
fn plain_breaks<T>(
    text: &[T],
    is_space: impl Fn(&T) -> bool,
    (width, indent): (usize, usize),
    out: &mut Vec<usize>,
) {
    let is_space = &is_space;
    let Some(text_start) = text.iter().position(|item| !is_space(item)) else {
        return;
    };
    let (mut start, mut max_cells) = (0, width.max(1));
    while text.len() - start > max_cells {
        let end = start + max_cells;
        let break_index = match is_space(&text[end]) {
            // Пробелы, которые не поместились, остаются в конце ряда.
            true => match text[end..].iter().position(|item| !is_space(item)) {
                Some(next_text) => end + next_text,
                None => return,
            },
            false => (text[start.max(text_start)..end].iter().rposition(is_space))
                .map_or(end, |space_index| start.max(text_start) + space_index + 1),
        };
        out.push(break_index);
        (start, max_cells) = (break_index, (width - indent).max(1));
    }
}

impl Editor {
    /// Ширина переноса строк в ячейках; ноль - строки не переносятся.
    pub fn wrap_width(&self) -> usize {
        self.wraps.width
    }

    /// Номера первых символов рядов продолжения строки `line`. Пусто, если строка занимает один ряд
    /// или она высокая.
    pub fn breaks(&self, line: usize) -> &[usize] {
        match self.is_tall(line) {
            true => &[],
            false => self.wraps.breaks(line),
        }
    }

    /// Отступ рядов продолжения строки `line` в ячейках.
    pub fn continuation_indent(&self, line: usize) -> usize {
        continuation_indent(self.buffer.content(line).chars(), self.row_cells())
    }

    /// Место текста вверху области просмотра: начало первого видимого ряда и доля ряда, на которую
    /// область сдвинута ниже него.
    pub fn top_position(&self) -> (TextPosition, f64) {
        let row = self.top.floor() as usize;
        let line = self.line_at(row);
        let row_index = row.saturating_sub(self.row_of(line));
        let column = match row_index.checked_sub(1) {
            Some(row_index) => self.breaks(line).get(row_index).copied().unwrap_or(0),
            None => 0,
        };

        (TextPosition { line, column }, self.top.fract())
    }

    /// Ряд экрана, в котором стоит место `position`.
    pub fn row_at(&self, position: TextPosition) -> usize {
        self.row_of(position.line) + self.row_in_line(position)
    }

    /// Номер ряда строки, в котором стоит место `position`: ноль - первый ряд.
    fn row_in_line(&self, position: TextPosition) -> usize {
        (self.breaks(position.line)).partition_point(|&start| start <= position.column)
    }

    /// Ячейка места `position` от начала его ряда на экране, вместе с отступом продолжения. К ней
    /// курсор стремится при движении по рядам. Табы в ряду продолжения считаются от его начала.
    pub fn row_column(&self, position: TextPosition) -> usize {
        self.row_columns(&[position])[0]
    }

    /// То же для каждого из мест `positions`. Место, перед которым в его ряду есть другое, считается
    /// от него: у множества курсоров одной длинной строки она проходится один раз.
    pub(super) fn row_columns(&self, positions: &[TextPosition]) -> Vec<usize> {
        let mut order: Vec<usize> = (0..positions.len()).collect();
        order.sort_unstable_by_key(|&index| (positions[index].line, positions[index].column));
        let mut columns = vec![0; positions.len()];
        let mut previous: Option<(TextPosition, usize)> = None;
        for index in order {
            let position = positions[index];
            let row_index = self.row_in_line(position);
            let (start, indent) = match row_index {
                0 => (0, 0),
                row_index => (
                    self.breaks(position.line)[row_index - 1],
                    self.continuation_indent(position.line),
                ),
            };
            let is_in_row =
                |known: &TextPosition| known.line == position.line && known.column >= start;
            let (from, cell) = previous
                .filter(|(known, _)| is_in_row(known))
                .map_or((start, indent), |(known, cell)| (known.column, cell));
            let text = self.buffer.line(position.line, from..position.column);
            columns[index] = cells::advance(&text, cell, self.indentation.tab_width);
            previous = Some((position, columns[index]));
        }

        columns
    }

    /// Ячейка места `position` от начала строки, без подсказок: этот номер колонки показывают
    /// пользователю.
    pub fn cell_column(&self, position: TextPosition) -> usize {
        cells::advance(
            &self.buffer.line(position.line, 0..position.column),
            0,
            self.indentation.tab_width,
        )
    }

    /// Место в ряду `row_index` строки `line` у ячейки `goal_column` от начала ряда на экране:
    /// сразу за последней графемой, которая целиком лежит левее неё. Если за рядом идёт
    /// продолжение, курсор не встаёт после его последней графемы: там он оказался бы уже в начале
    /// следующего ряда.
    pub(super) fn column_in_row(&self, line: usize, row_index: usize, goal_column: usize) -> usize {
        let breaks = self.breaks(line);
        let row_index = row_index.min(breaks.len());
        let (start, indent) = match row_index {
            0 => (0, 0),
            row_index => (breaks[row_index - 1], self.continuation_indent(line)),
        };
        let end = (breaks.get(row_index)).map_or(self.len(line), |&next_start| {
            self.grapheme_boundary(line, next_start - 1, false)
        });
        // Ряд просматривается не дальше 256 символов за ячейкой цели, поэтому в строке из одних
        // комбинирующих символов курсор встанет левее неё.
        let search_end = end.min(start + goal_column.saturating_sub(indent) + 256);
        let text = self.buffer.line(line, start..search_end);
        let fitting = cells::graphemes(&text, indent, self.indentation.tab_width)
            .take_while(|grapheme| grapheme.end <= goal_column);

        fitting
            .last()
            .map_or(start, |grapheme| start + grapheme.next())
            .min(end)
    }

    /// Начало ряда, в котором стоит место `position`, или его конец при `to_end`. Если место уже
    /// там, то начало или конец всей строки.
    pub(super) fn row_edge(&self, position: TextPosition, to_end: bool) -> usize {
        let breaks = self.breaks(position.line);
        let row_index = self.row_in_line(position);
        let edge = match to_end {
            true => (breaks.get(row_index)).map_or(self.len(position.line), |&next_start| {
                self.grapheme_boundary(position.line, next_start - 1, false)
            }),
            false => row_index
                .checked_sub(1)
                .map_or(0, |row_index| breaks[row_index]),
        };
        match (edge == position.column, to_end) {
            (true, true) => self.len(position.line),
            (true, false) => 0,
            (false, _) => edge,
        }
    }

    /// Переносит строки по ширине `width` ячеек; ноль выключает перенос. Верх области просмотра
    /// остаётся на том же месте текста. Возвращает, сменилась ли ширина.
    pub(super) fn wrap(&mut self, width: usize) -> bool {
        if width == self.wraps.width {
            return false;
        }
        self.relayout(|editor| editor.wraps.width = width);
        if width > 0 {
            self.left = 0.0;
        }

        true
    }

    /// Переносит строки по ширине `width` ячеек, но в большом тексте, где они уже перенесены по
    /// другой, - только у области просмотра в `row_count` рядов: пока меняется ширина окна, это
    /// делается на каждый кадр. Остальные до `FinishWrap` стоят по прежней ширине. Возвращает,
    /// сменилась ли ширина.
    pub(super) fn wrap_visible(&mut self, width: usize, row_count: usize) -> bool {
        self.wraps.visible_rows = row_count;
        if self.is_wrapped_at_once() || width == 0 || width == self.wraps.width {
            return self.wrap(width);
        }
        self.relayout_visible(|editor| editor.wraps.width = width);

        true
    }

    /// Дешевле ли перенести весь текст сразу: он невелик или ещё не перенесён.
    fn is_wrapped_at_once(&self) -> bool {
        self.wraps.width == 0 || self.buffer.text.len_bytes() < LARGE_TEXT_SIZE
    }

    /// Меняет то, от чего зависят разрывы, и считает их заново только у области просмотра и у
    /// курсоров: остальные до `FinishWrap` прежние.
    fn relayout_visible(&mut self, change: impl FnOnce(&mut Self)) {
        self.keep_top(|editor| {
            change(editor);
            editor.wraps.is_partial = true;
            let mut breaks = editor.breaks_around_top(editor.wraps.visible_rows);
            // Место курсора в ряду считается и тогда, когда его не видно.
            let caret_lines: BTreeSet<usize> =
                editor.carets().map(|caret| caret.position.line).collect();
            for line in caret_lines {
                if let Err(index) = breaks.binary_search_by_key(&line, |entry| entry.0) {
                    breaks.insert(index, (line, editor.computed_breaks(line)));
                }
            }
            editor.replace_breaks(breaks);
        });
    }

    /// Разрывы строк на экране в `row_count` рядов, а с ними строк на экран выше и на экран ниже: их
    /// может показать прокрутка, пока остальные не посчитаны.
    fn breaks_around_top(&self, row_count: usize) -> Vec<LineBreaks> {
        let (top_position, _) = self.top_position();
        let line_breaks = |line: usize| (line, self.computed_breaks(line));
        let mut breaks = Vec::new();
        let (mut line, mut rows_above) = (top_position.line, 0);
        while rows_above < row_count
            && let Some(previous) = self.visible_line_above(line)
        {
            breaks.push(line_breaks(previous));
            rows_above += breaks.last().map_or(0, |(_, starts)| starts.len()) + 1;
            line = previous;
        }
        breaks.reverse();
        let (mut next_line, mut rows_below) = (Some(top_position.line), 0);
        while let Some(line) = next_line.filter(|_| rows_below < 2 * row_count) {
            let entry = line_breaks(line);
            // Ряды верхней строки, которые выше области просмотра, экрана не занимают.
            let hidden_rows = match line == top_position.line {
                true => entry
                    .1
                    .partition_point(|&start| start <= top_position.column),
                false => 0,
            };
            rows_below += entry.1.len() + 1 - hidden_rows;
            breaks.push(entry);
            next_line = self.visible_line_below(line);
        }

        breaks
    }

    /// Работа, которая переносит все строки, если по нынешней ширине перенесены не все.
    pub fn pending_wrap(&self) -> Option<WrapWork> {
        self.wraps.is_partial.then(|| WrapWork {
            text: self.buffer.text.clone(),
            inlays: self.inlays.clone(),
            row_cells: self.row_cells(),
            stamp: self.wrap_stamp(),
        })
    }

    /// Номера текста и разрывов.
    fn wrap_stamp(&self) -> (u64, u64) {
        (self.buffer.revision(), self.wraps.version)
    }

    /// Ставит разрывы, которые посчитал `WrapWork`; верх области просмотра остаётся на том же месте
    /// текста. Возвращает `false`, если текст или разрывы с тех пор сменились.
    pub(super) fn finish_wrap(&mut self, wrapped_lines: WrappedLines) -> bool {
        if !self.wraps.is_partial || wrapped_lines.stamp != self.wrap_stamp() {
            return false;
        }
        self.keep_top(|editor| {
            let wraps = &mut editor.wraps;
            wraps.breaks_by_line = wrapped_lines.breaks_by_line;
            wraps.extra_rows_before = wrapped_lines.extra_rows_before;
            wraps.is_partial = false;
        });

        true
    }

    /// Задаёт отступ файла. От ширины таба зависят разрывы строк: в большом тексте сразу считаются
    /// только видимые, как в `wrap_visible`. Возвращает, сменился ли отступ.
    pub(super) fn set_indentation(&mut self, indentation: Indentation) -> bool {
        let old_indentation = self.indentation;
        if old_indentation.tab_width != indentation.tab_width {
            let change = |editor: &mut Self| editor.indentation = indentation;
            match self.is_wrapped_at_once() {
                true => self.relayout(change),
                false => self.relayout_visible(change),
            }
        }
        self.indentation = indentation;

        old_indentation != indentation
    }

    /// Меняет то, от чего зависят разрывы, и считает их заново; верх области просмотра остаётся на
    /// том же месте текста.
    fn relayout(&mut self, change: impl FnOnce(&mut Self)) {
        self.keep_top(|editor| {
            change(editor);
            editor.rewrap_all();
        });
    }

    /// Место текста, за которое держится верх области просмотра, и на сколько рядов верх ниже него.
    /// Ряды высокой строки и пустые с местами текста не связаны: первые считаются от начала строки,
    /// а пустые - от её последнего ряда, потому что стоят под текстом, сколько бы рядов он ни
    /// занял. Над первой строкой файла верх выше своего места, и число отрицательное.
    pub(super) fn top_anchor(&self) -> (TextPosition, f64) {
        let (top_position, _) = self.top_position();
        let line = top_position.line;
        let last_text_row = self.row_of(line) + self.breaks(line).len();
        let position = match self.is_tall(line) || self.top.floor() as usize <= last_text_row {
            true => top_position,
            false => TextPosition {
                line,
                column: self.buffer.line_len(line),
            },
        };

        (position, self.top - self.row_at(position) as f64)
    }

    /// Меняет ряды и ставит верх области просмотра на прежнее место текста, а если его строку при
    /// этом свернули - на строку, под которой она скрыта. Возвращает ответ `change`.
    pub(super) fn keep_top<R>(&mut self, change: impl FnOnce(&mut Self) -> R) -> R {
        let (position, rows_below) = self.top_anchor();
        let result = change(self);
        let top = match self.is_hidden(position.line) {
            true => self.row_of(position.line) as f64,
            false => self.row_at(position) as f64 + rows_below,
        };
        self.top = top.clamp(0.0, (self.rows() - 1) as f64);

        result
    }

    /// Ширина переноса и ширина таба в ячейках.
    fn row_cells(&self) -> (usize, usize) {
        (self.wraps.width, self.indentation.tab_width)
    }

    /// Считает разрывы всех строк заново.
    fn rewrap_all(&mut self) {
        self.wraps.revision = self.buffer.revision();
        self.wraps.breaks_by_line.clear();
        self.wraps.is_partial = false;
        if self.wraps.width > 0 {
            self.wraps.breaks_by_line =
                all_breaks(&self.buffer.text, &self.inlays, self.row_cells());
        }
        self.wraps.recount();
    }

    /// Пересчитывает разрывы строк, задетых правками текста.
    pub(super) fn rewrap(&mut self) {
        let revision = self.buffer.revision();
        let old_revision = std::mem::replace(&mut self.wraps.revision, revision);
        if old_revision == revision || self.wraps.width == 0 {
            return;
        }
        let Some(changes) = self.buffer.changes_since(old_revision) else {
            return self.rewrap_all();
        };
        let row_cells = self.row_cells();
        let lines = &mut self.wraps.breaks_by_line;
        // Первая и последняя строка каждого задетого куска, в номерах после всех правок.
        let mut edited_ranges: Vec<(usize, usize)> = Vec::new();
        for change in changes {
            let (start, old_end, new_end) =
                (change.start.line, change.old_end.line, change.new_end.line);
            let line_offset = new_end as isize - old_end as isize;
            let shift_line = |line: usize, to_end: bool| match line {
                line if line < start => line,
                line if line > old_end => line.saturating_add_signed(line_offset),
                _ if to_end => new_end,
                _ => start,
            };
            for (first, last) in &mut edited_ranges {
                (*first, *last) = (shift_line(*first, false), shift_line(*last, true));
            }
            // Правки одной строки идут подряд: новый кусок для каждой не нужен.
            if edited_ranges.last() != Some(&(start, new_end)) {
                edited_ranges.push((start, new_end));
            }
            // Строки идут по порядку, поэтому задетые правкой лежат подряд.
            let first = lines.partition_point(|(line, _)| *line < start);
            let end = first + lines[first..].partition_point(|(line, _)| *line <= old_end);
            if first < end {
                lines.drain(first..end);
            }
            if line_offset != 0 {
                for (line, _) in &mut lines[first..] {
                    *line = line.saturating_add_signed(line_offset);
                }
            }
        }
        let last_line = self.buffer.line_count() - 1;
        let edited_lines: BTreeSet<usize> = (edited_ranges.into_iter())
            .flat_map(|(first, last)| first..=last.min(last_line))
            .collect();
        lines.retain(|(line, _)| !edited_lines.contains(line));
        let mut starts = Vec::new();
        for index in edited_lines {
            let line_inlays = inlays_on_line(&self.inlays, index);
            push_breaks(
                &Cow::from(self.buffer.content(index)),
                row_cells,
                line_inlays,
                &mut starts,
            );
            if !starts.is_empty() {
                lines.push((index, std::mem::take(&mut starts).into_boxed_slice()));
            }
        }
        lines.sort_by_key(|(line, _)| *line);
        self.wraps.recount();
    }

    /// Пересчитывает разрывы строк `lines`; верх области просмотра остаётся на том же месте текста.
    pub(super) fn rewrap_lines(&mut self, lines: &[usize]) {
        if self.wraps.width > 0 && !lines.is_empty() {
            let line_count = self.buffer.line_count();
            let lines = lines.iter().filter(|&&line| line < line_count);
            let breaks = lines
                .map(|&line| (line, self.computed_breaks(line)))
                .collect();
            self.keep_top(|editor| editor.replace_breaks(breaks));
        }
    }

    /// Разрывы строки `line` по нынешней ширине.
    fn computed_breaks(&self, line: usize) -> Box<[usize]> {
        let mut starts = Vec::new();
        push_breaks(
            &Cow::from(self.buffer.content(line)),
            self.row_cells(),
            inlays_on_line(&self.inlays, line),
            &mut starts,
        );

        starts.into()
    }

    /// Заменяет разрывы строк на `breaks`: строки идут по порядку, у строки в один ряд разрывов нет.
    fn replace_breaks(&mut self, breaks: Vec<LineBreaks>) {
        let (Some(&(first, _)), Some(&(last, _))) = (breaks.first(), breaks.last()) else {
            return;
        };
        let entries = &mut self.wraps.breaks_by_line;
        let start = entries.partition_point(|entry| entry.0 < first);
        let end = entries.partition_point(|entry| entry.0 <= last);
        let is_replaced =
            |line: usize| (breaks.binary_search_by_key(&line, |entry| entry.0)).is_ok();
        let mut new_entries: Vec<LineBreaks> = (entries[start..end].iter_mut())
            .filter(|entry| !is_replaced(entry.0))
            .map(std::mem::take)
            .collect();
        new_entries.extend(breaks.into_iter().filter(|entry| !entry.1.is_empty()));
        new_entries.sort_unstable_by_key(|entry| entry.0);
        entries.splice(start..end, new_entries);
        self.wraps.recount();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::super::{Command, Gap, Motion};
    use super::*;
    use crate::{TAB_WIDTH, buffer::tests::buffer};

    fn line_breaks(text: &str, width: usize) -> Vec<usize> {
        let mut out = Vec::new();
        push_breaks(text, (width, TAB_WIDTH), &[], &mut out);

        out
    }

    #[test]
    fn line_breaks_after_the_last_space_that_fits_else_inside_the_word() {
        assert_eq!(line_breaks("коротко", 10), []);
        // "раз два " - восемь ячеек, "три" не помещается.
        assert_eq!(line_breaks("раз два три", 10), [8]);
        assert_eq!(line_breaks("abcdefghijkl", 5), [5, 8, 11]);
        // Пробел, не поместившийся в ряд, висит в его конце.
        assert_eq!(line_breaks("abcde fgh", 5), [6]);
        // Ряды продолжения уже на отступ строки и ещё два.
        assert_eq!(line_breaks("  aaaa bbbb cccc", 8), [7, 12]);
        // Таб тянется до своей ячейки: "\t\tab" занимает десять ячеек. Внутри отступа ряд не
        // рвётся.
        assert_eq!(line_breaks("\t\tab", 9), [3]);
        // Пробелы в конце строки нового ряда не дают.
        assert_eq!(line_breaks("abcde   ", 5), []);
    }

    #[test]
    fn columns_counted_together_are_those_counted_alone() {
        let mut editor = Editor::new(buffer(
            "wrap-columns",
            "\tаб 漢字\t слово 😀 e\u{301}!\n  b\tc\n",
        ));
        for width in [0, 12] {
            editor.wrap(width);
            let mut positions = Vec::new();
            for line in 0..editor.buffer().line_count() {
                let text = editor.buffer().line(line, 0..usize::MAX).into_owned();
                let starts = cells::graphemes(&text, 0, TAB_WIDTH).map(|it| it.column);
                positions.extend(starts.map(|column| TextPosition { line, column }));
            }
            positions.reverse();
            positions.swap(0, 3);
            let alone: Vec<usize> = positions.iter().map(|&it| editor.row_column(it)).collect();
            assert_eq!(editor.row_columns(&positions), alone, "{width}");
        }
    }

    /// Курсоры одной длинной строки обходятся одним проходом по ней, сколько бы их ни было.
    #[test]
    fn many_carets_of_a_long_line_cost_one_pass() {
        let line = "ab, ".repeat(250_000);
        let editor = Editor::new(buffer("wrap-carets", &line));
        let place = |index: usize| TextPosition {
            line: 0,
            column: index * 100,
        };
        let positions: Vec<TextPosition> = (0..10_000).map(place).collect();
        let time_of = |positions: &[TextPosition]| {
            let started_at = std::time::Instant::now();
            std::hint::black_box(editor.row_columns(positions));

            started_at.elapsed()
        };
        let alone = time_of(&positions[9_999..]);
        let together = time_of(&positions);
        // По отдельности они стоили бы тысяч проходов.
        assert!(together < alone * 200, "{together:?} против {alone:?}");
    }

    /// Строки файла кончаются и одиночным `\r`, а большой текст переносят несколько потоков.
    #[test]
    fn lines_of_a_large_text_are_wrapped_under_their_numbers() {
        for (name, line_break) in [("wrap-lf", "\n"), ("wrap-cr", "\r"), ("wrap-crlf", "\r\n")] {
            let mut text = String::new();
            for index in 0..60_000 {
                text.push_str(["раз два три", "abc", "", "\tab cd ef"][index % 4]);
                text.push_str(&"-".repeat(index % 7));
                text.push_str(line_break);
            }
            while text.len() < LARGE_TEXT_SIZE {
                text.push_str("ещё одна длинная строка");
                text.push_str(line_break);
            }
            let mut editor = Editor::new(buffer(name, &text));
            editor.apply(Command::Wrap(8));
            for line in (0..editor.buffer().line_count()).step_by(97) {
                let mut breaks = Vec::new();
                let content = Cow::from(editor.buffer.content(line));
                push_breaks(&content, (8, TAB_WIDTH), &[], &mut breaks);
                assert_eq!(editor.breaks(line), breaks, "{name}: {line}");
            }
        }
    }

    #[test]
    fn rows_are_broken_by_the_tab_width_of_the_file() {
        let mut editor = Editor::new(buffer("tab-width", "\tab cd\nдва\n"));
        editor.apply(Command::Wrap(10));
        assert_eq!((editor.rows(), editor.breaks(0)), (3, &[][..]));
        let end = TextPosition { line: 0, column: 3 };
        assert_eq!(editor.cell_column(end), 6);
        let indentation = Indentation {
            tab_width: 8,
            ..Indentation::default()
        };
        assert!(editor.apply(Command::SetIndentation(indentation)));
        assert_eq!((editor.rows(), editor.breaks(0)), (4, &[4][..]));
        assert_eq!(editor.cell_column(end), 10);
        assert!(!editor.apply(Command::SetIndentation(indentation)));
        // Правка считает разрывы строки по той же ширине таба.
        editor.apply(Command::Type("\t".into()));
        assert_eq!(editor.breaks(0), [2]);
    }

    #[test]
    fn wide_signs_take_two_cells_of_a_row_and_are_never_split() {
        // "漢漢" - четыре ячейки, третий символ не помещается. Ряд продолжения - три ячейки.
        assert_eq!(line_breaks("漢漢漢漢", 5), [2, 3]);
        // Семья из пяти символов - одна графема в две ячейки.
        assert_eq!(line_breaks("ab👨\u{200d}👩\u{200d}👧cd", 3), [2, 7]);
        // Комбинирующий символ ячейки не занимает.
        assert_eq!(line_breaks("e\u{301}e\u{301}e\u{301}", 3), []);
    }

    #[test]
    fn plain_lines_break_as_any_other() {
        let words = ["a", "bb", "ccc", "dddddddd", " ", "  "];
        let mut random = 7usize;
        let mut next_random = || {
            random = random
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);

            random >> 33
        };
        let mut texts = HashSet::new();
        for _ in 0..2000 {
            let word_count = next_random() % 30;
            let text: String = (0..word_count).map(|_| words[next_random() % 6]).collect();
            let width = 3 + next_random() % 12;
            let row_width = (width, continuation_indent(text.chars(), (width, TAB_WIDTH)));
            let (mut quick_breaks, mut full_breaks) = (Vec::new(), Vec::new());
            plain_breaks(
                text.as_bytes(),
                |&byte| byte == b' ',
                row_width,
                &mut quick_breaks,
            );
            cell_breaks(
                &text,
                (row_width.0, row_width.1, TAB_WIDTH),
                &[],
                &mut full_breaks,
            );
            assert_eq!(quick_breaks, full_breaks, "{text:?} {width}");
            texts.insert(text);
        }
        assert!(texts.len() > 1500, "разных строк: {}", texts.len());
    }

    #[test]
    fn continuation_is_indented_by_the_line_and_a_little_more() {
        let text = "\t  x";
        assert_eq!(continuation_indent(text.chars(), (40, TAB_WIDTH)), 8);
        assert_eq!(continuation_indent(text.chars(), (10, TAB_WIDTH)), 5);
    }

    fn wrapped(text: &str, width: usize) -> Editor {
        let name = format!("wrap-{width}-{}", text.len());
        let mut editor = Editor::new(buffer(&name, text));
        editor.apply(Command::Wrap(width));

        editor
    }

    #[test]
    fn rows_count_continuations_and_skip_folded_lines() {
        let mut editor = wrapped("a\nbbb ccc ddd\ne\nfff ggg\nh", 6);
        assert_eq!(editor.breaks(1), [4, 8]);
        assert_eq!(editor.rows(), 8);
        assert_eq!(
            [0, 1, 2, 3, 4].map(|line| editor.row_of(line)),
            [0, 1, 4, 5, 7]
        );
        assert_eq!(
            [0, 1, 2, 3, 4, 5, 6, 7].map(|row| editor.line_at(row)),
            [0, 1, 1, 1, 2, 3, 3, 4]
        );
        let position = |column| TextPosition { line: 1, column };
        assert_eq!(
            [0, 3, 4, 8, 11].map(|column| editor.row_at(position(column))),
            [1, 1, 2, 3, 3]
        );
        // Свёрнутые строки не дают рядов, свёрнутая строка переносится сама.
        editor.apply(Command::Fold(1, 3));
        assert_eq!(editor.rows(), 5);
        assert_eq!(
            [0, 1, 2, 3, 4].map(|row| editor.line_at(row)),
            [0, 1, 1, 1, 4]
        );
        assert_eq!(editor.row_of(3), 1);
        // Высокая строка занимает свои ряды, а не ряды переноса.
        editor.apply(Command::FoldTall {
            head: 1,
            last: 2,
            rows: 2,
        });
        assert_eq!(editor.rows(), 6);
        assert_eq!(editor.rows_of(1), 2);
        assert_eq!(editor.row_of(3), 3);
    }

    #[test]
    fn edits_rewrap_only_the_touched_lines_and_shift_the_rest() {
        let mut editor = wrapped("aaaa bbbb\nc\ndddd eeee", 6);
        assert_eq!((editor.breaks(0), editor.breaks(2)), (&[5][..], &[5][..]));
        let place_caret = |editor: &mut Editor, line, column| {
            let caret_position = TextPosition { line, column };
            editor.apply(Command::SetCaret {
                caret_position,
                select: false,
            });
        };
        place_caret(&mut editor, 1, 1);
        editor.apply(Command::Insert("\nxxxx yyyy zzzz".into()));
        assert_eq!(editor.breaks(2), [5, 10]);
        assert_eq!(editor.breaks(3), [5]);
        assert_eq!(editor.rows(), 8);
        editor.apply(Command::Undo);
        assert_eq!((editor.breaks(2), editor.rows()), (&[5][..], 5));
        place_caret(&mut editor, 0, 0);
        editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 1, column: 0 },
            select: true,
        });
        editor.apply(Command::Delete(Motion::Right));
        assert_eq!(editor.breaks(0), []);
        assert_eq!((editor.breaks(1), editor.rows()), (&[5][..], 3));
        // Без переноса у каждой строки один ряд.
        editor.apply(Command::Wrap(0));
        assert_eq!(editor.rows(), 2);
    }

    #[test]
    fn cursor_walks_rows_of_a_wrapped_line_keeping_its_place_on_screen() {
        // Ширина 12: "    aaa bbb ccc ddd" рвётся на "    aaa bbb " | "ccc " | "ddd", отступ
        // продолжения 6.
        let mut editor = wrapped("x\n    aaa bbb ccc ddd\ny", 12);
        assert_eq!(editor.breaks(1), [12, 16]);
        let move_caret = |editor: &mut Editor, motion| {
            editor.apply(Command::Move {
                motion,
                select: false,
            });

            (editor.caret_position().line, editor.caret_position().column)
        };
        editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 1, column: 7 },
            select: false,
        });
        // Колонка 7 на экране: во втором ряду это второй символ после отступа 6.
        assert_eq!(move_caret(&mut editor, Motion::Lines(1)), (1, 13));
        assert_eq!(move_caret(&mut editor, Motion::Lines(1)), (1, 17));
        assert_eq!(move_caret(&mut editor, Motion::Lines(1)), (2, 1));
        assert_eq!(move_caret(&mut editor, Motion::Lines(-1)), (1, 17));
        // Home и End сначала ведут к краю ряда, а потом к краю строки.
        assert_eq!(move_caret(&mut editor, Motion::LineStart), (1, 16));
        assert_eq!(move_caret(&mut editor, Motion::LineStart), (1, 0));
        assert_eq!(move_caret(&mut editor, Motion::LineEnd), (1, 11));
        assert_eq!(move_caret(&mut editor, Motion::LineEnd), (1, 19));
        // Новый курсор строкой ниже встаёт в следующий ряд той же строки.
        editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 1, column: 1 },
            select: false,
        });
        assert!(editor.apply(Command::AddCaretLine(1)));
        let carets: Vec<_> = editor.carets().map(|caret| caret.position.column).collect();
        assert_eq!(carets, [1, 12]);
    }

    #[test]
    fn view_keeps_its_place_when_inlays_above_add_rows() {
        let mut editor = wrapped(&"aaaa bbbb\n".repeat(20), 10);
        editor.apply(Command::Scroll(7.5));
        let inlay = |line| Inlay {
            at: TextPosition { line, column: 5 },
            label: "x".into(),
        };
        editor.apply(Command::Inlays(vec![inlay(1), inlay(3), inlay(9)]));
        assert_eq!(editor.top(), 9.5, "две строки выше заняли ещё по ряду");
        assert_eq!(
            editor.top_position(),
            (TextPosition { line: 7, column: 0 }, 0.5)
        );
        editor.apply(Command::Inlays(Vec::new()));
        assert_eq!(editor.top(), 7.5);
        // Верх внутри высокой строки остаётся в её ряду.
        editor.apply(Command::FoldTall {
            head: 5,
            last: 6,
            rows: 6,
        });
        editor.apply(Command::Scroll(7.5 - editor.top()));
        editor.apply(Command::Inlays(vec![inlay(1)]));
        assert_eq!(editor.top(), 8.5);
    }

    #[test]
    fn view_keeps_its_place_when_the_width_changes() {
        let text = "aaaa bbbb cccc\n".repeat(10);
        let mut editor = wrapped(&text, 10);
        assert_eq!(editor.rows(), 21);
        editor.apply(Command::Scroll(7.5));
        // Ряд 7 - второй ряд строки 3: без переноса он в ряду строки 3.
        assert!(editor.apply(Command::Wrap(20)));
        assert_eq!(editor.top(), 3.5);
        assert!(!editor.apply(Command::Wrap(20)));
        assert!(!editor.apply(Command::ScrollSideways(3.0)));
    }

    /// Верх экрана на пустых рядах остаётся на том же пустом ряду, сколько бы рядов ни заняла
    /// строка над ними.
    #[test]
    fn view_keeps_its_empty_row_when_the_width_changes() {
        let mut editor = wrapped("aaaa bbbb cccc dddd eeee ffff\nx\ny", 5);
        let gap = |next_line| Gap { next_line, rows: 8 };
        editor.apply(Command::Gaps(vec![gap(1)]));
        // Посреди четвёртого пустого ряда под строкой.
        let empty_row = |editor: &Editor| editor.breaks(0).len() as f64 + 4.5;
        let old_top = empty_row(&editor);
        editor.apply(Command::Scroll(old_top));
        editor.apply(Command::Wrap(15));
        assert!(editor.top() < old_top, "рядов у строки стало меньше");
        assert_eq!(editor.top(), empty_row(&editor));
        editor.apply(Command::Wrap(5));
        assert_eq!(editor.top(), old_top);
        // Пустые ряды над первой строкой от её рядов не зависят.
        editor.apply(Command::Gaps(vec![gap(0)]));
        editor.apply(Command::Scroll(3.0 - editor.top()));
        editor.apply(Command::Wrap(15));
        assert_eq!(editor.top(), 3.0);
    }

    /// Курсор стоит на строке с прежними разрывами: когда готовы все, стрелка вниз ведёт в ту же
    /// ячейку экрана. Цель, оставшаяся от длинной строки, при этом не теряется.
    #[test]
    fn arrow_goes_straight_after_the_whole_text_is_wrapped() {
        const LINE: usize = 30_000;
        let place = |editor: &mut Editor, line, column| {
            editor.apply(Command::SetCaret {
                caret_position: TextPosition { line, column },
                select: false,
            });
        };
        let mut editor = wrapped(&large_text(), 12);
        editor.apply(Command::WrapVisible { width: 8, rows: 40 });
        // "раз два три четыре пять": при ширине 12 курсор в первом ряду, при 8 - во втором.
        place(&mut editor, LINE, 10);
        let old_column = editor.row_column(editor.caret_position());
        assert!(finish(&mut editor));
        let column = editor.row_column(editor.caret_position());
        assert_ne!(column, old_column);
        assert_eq!(editor.goal_column, column);

        // Из четвёртой ячейки строки "abc" на строку " -": её ряды не меняются.
        editor.apply(Command::WrapVisible {
            width: 12,
            rows: 40,
        });
        place(&mut editor, LINE + 9, 3);
        editor.apply(Command::Move {
            motion: Motion::Lines(1),
            select: false,
        });
        let goal_column = editor.goal_column;
        assert_ne!(goal_column, editor.row_column(editor.caret_position()));
        assert!(finish(&mut editor));
        assert_eq!(editor.goal_column, goal_column);
    }

    /// Большой текст, где длинные и короткие строки идут вперемешку.
    fn large_text() -> String {
        let mut text = String::new();
        for index in 0..60_000 {
            text.push_str(["раз два три четыре пять", "abc", "", "\tab cd ef gh"][index % 4]);
            text.push_str(&" -".repeat(index % 7));
            text.push('\n');
        }
        assert!(text.len() > LARGE_TEXT_SIZE);

        text
    }

    fn all_line_breaks(editor: &Editor) -> Vec<&[usize]> {
        (0..editor.buffer().line_count())
            .map(|line| editor.breaks(line))
            .collect()
    }

    fn finish(editor: &mut Editor) -> bool {
        let work = editor.pending_wrap().expect("перенесены не все строки");

        editor.apply(Command::FinishWrap(work.run(|| true).unwrap()))
    }

    /// При новой ширине строки на экране, на экран выше и ниже и строка курсора сразу перенесены по
    /// ней, а после `FinishWrap` - все. Верх области просмотра остаётся на своём тексте.
    #[test]
    fn large_text_is_wrapped_on_the_screen_first() {
        const ROWS: usize = 40;
        let text = large_text();
        for (old_width, width, fold) in [
            (12, 8, None),
            (8, 20, None),
            (8, 12, Some((30_010, 45_000))),
        ] {
            let mut expected = wrapped(&text, width);
            let mut editor = wrapped(&text, old_width);
            for editor in [&mut expected, &mut editor] {
                if let Some((head, last)) = fold {
                    editor.apply(Command::Fold(head, last));
                }
                let caret_position = TextPosition {
                    line: 100,
                    column: 15,
                };
                editor.apply(Command::SetCaret {
                    caret_position,
                    select: false,
                });
            }
            editor.apply(Command::Scroll(editor.row_of(30_000) as f64 + 0.5));
            let top_position = editor.top_position();
            assert!(editor.pending_wrap().is_none());
            let rows = ROWS;
            assert!(editor.apply(Command::WrapVisible { width, rows }));
            assert_eq!(editor.top_position(), top_position);
            let top = editor.top() as usize;
            for row in top - ROWS..top + 2 * ROWS {
                let line = editor.line_at(row);
                assert_eq!(editor.breaks(line), expected.breaks(line), "{line}");
            }
            assert_eq!(editor.breaks(100), expected.breaks(100));
            assert_ne!(all_line_breaks(&editor), all_line_breaks(&expected));
            let caret_position = editor.caret_position();
            assert_eq!(editor.goal_column, editor.row_column(caret_position));

            assert!(finish(&mut editor));
            assert!(editor.pending_wrap().is_none());
            assert_eq!(all_line_breaks(&editor), all_line_breaks(&expected));
            assert_eq!(editor.rows(), expected.rows());
            assert_eq!(editor.top_position(), top_position);
        }
    }

    /// Новая ширина таба в большом тексте - как новая ширина места: сначала строки на экране, а
    /// остальные считает `WrapWork`.
    #[test]
    fn new_tab_width_wraps_a_large_text_on_the_screen_first() {
        const ROWS: usize = 40;
        let text = large_text();
        let indentation = Indentation {
            tab_width: 7,
            ..Indentation::default()
        };
        let mut expected = Editor::new(buffer("wrap", &text));
        expected.apply(Command::SetIndentation(indentation));
        expected.apply(Command::Wrap(12));
        let mut editor = wrapped(&text, 20);
        editor.apply(Command::WrapVisible {
            width: 12,
            rows: ROWS,
        });
        assert!(finish(&mut editor));
        editor.apply(Command::Scroll(editor.row_of(30_000) as f64));
        assert!(editor.apply(Command::SetIndentation(indentation)));
        let top = editor.top() as usize;
        for row in top..top + ROWS {
            let line = editor.line_at(row);
            assert_eq!(editor.breaks(line), expected.breaks(line), "{line}");
        }
        assert_ne!(all_line_breaks(&editor), all_line_breaks(&expected));
        assert!(finish(&mut editor));
        assert_eq!(all_line_breaks(&editor), all_line_breaks(&expected));
    }

    /// Правки многих курсоров сдвигают и пересчитывают те же строки, что и перенос всего текста.
    #[test]
    fn edits_of_many_carets_keep_the_breaks_of_every_line() {
        let mut editor = wrapped(&"aaaa bbbb\nc\ndddd eeee\n".repeat(10), 6);
        for line in [0, 1, 4, 5, 14, 29] {
            let position = TextPosition { line, column: 1 };
            editor.apply(Command::ToggleCaret(position));
        }
        for command in [
            Command::Insert("xx yy zz".into()),
            Command::Insert("\n".into()),
            Command::Delete(Motion::Left),
            Command::Insert("q\nww ee rr\n".into()),
            Command::Delete(Motion::WordLeft),
            Command::Delete(Motion::Lines(1)),
            Command::Undo,
        ] {
            assert!(editor.apply(command));
            let text = editor.buffer().text.to_string();
            let expected = wrapped(&text, 6);
            assert_eq!(all_line_breaks(&editor), all_line_breaks(&expected));
            assert_eq!(editor.rows(), expected.rows());
        }
    }

    /// Итог, посчитанный для прежнего текста, прежней ширины или прежних подсказок, не ставится.
    #[test]
    fn outdated_wrap_is_refused() {
        let mut editor = wrapped(&large_text(), 12);
        let narrow = |width| Command::WrapVisible { width, rows: 10 };
        editor.apply(narrow(8));
        let inlay = Inlay {
            at: TextPosition { line: 4, column: 3 },
            label: "подсказка".into(),
        };
        for command in [
            Command::Insert("раз два три четыре\n".into()),
            narrow(9),
            Command::Inlays(vec![inlay]),
        ] {
            let outdated_work = editor.pending_wrap().unwrap();
            editor.apply(command);
            let wrapped_lines = outdated_work.run(|| true).unwrap();
            assert!(!editor.apply(Command::FinishWrap(wrapped_lines)));
        }
        assert!(finish(&mut editor));
        for line in (0..2_000).chain(59_000..60_000) {
            assert_eq!(
                *editor.breaks(line),
                *editor.computed_breaks(line),
                "{line}"
            );
        }
        assert!(editor.pending_wrap().is_none());
        editor.apply(narrow(8));
        assert!(editor.pending_wrap().unwrap().run(|| false).is_none());
        editor.apply(Command::Wrap(0));
        assert!(editor.pending_wrap().is_none(), "переноса больше нет");
    }

    #[test]
    fn small_text_is_wrapped_whole_at_once() {
        let mut editor = wrapped(&"aaaa bbbb\n".repeat(200), 10);
        editor.apply(Command::WrapVisible { width: 6, rows: 1 });
        assert!(editor.pending_wrap().is_none());
        assert_eq!(editor.breaks(199), [5]);
    }
}
