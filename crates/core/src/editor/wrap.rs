//! Перенос длинных строк по ширине области: где рвать строку, с каким отступом её продолжать и как
//! пересчитать разрывы после правок.

use std::{borrow::Cow, ops::Range, thread};

use ropey::Rope;

use super::{Editor, Inlay, inlays::inlays_on_line};
use crate::buffer::TextPosition;
use crate::{cells, indentation::Indentation};

/// Отступ продолжения строки сверх отступа самой строки, в ячейках.
const CONTINUATION_INDENT: usize = 2;

/// Размер текста в байтах, начиная с которого все строки переносит несколько потоков.
const PARALLEL_SIZE: usize = 1 << 20;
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
        let mut row_count = 0;
        self.extra_rows_before.clear();
        self.extra_rows_before.push(0);
        for (_, breaks) in &self.breaks_by_line {
            row_count += breaks.len();
            self.extra_rows_before.push(row_count);
        }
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

/// Начала рядов продолжения всех строк текста. Строки большого текста делятся между потоками: пока
/// меняется ширина окна, перенос считается заново на каждый кадр.
fn all_breaks(text: &Rope, inlays: &[Inlay], row_cells: (usize, usize)) -> Vec<LineBreaks> {
    let line_count = text.len_lines();
    let thread_count = match text.len_bytes() >= PARALLEL_SIZE {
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
        let (start, indent) = match self.row_in_line(position) {
            0 => (0, 0),
            row_index => (
                self.breaks(position.line)[row_index - 1],
                self.continuation_indent(position.line),
            ),
        };

        cells::advance(
            &self.buffer.line(position.line, start..position.column),
            indent,
            self.indentation.tab_width,
        )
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

    /// Задаёт отступ файла. От ширины таба зависят разрывы строк. Возвращает, сменился ли отступ.
    pub(super) fn set_indentation(&mut self, indentation: Indentation) -> bool {
        let old_indentation = self.indentation;
        if old_indentation.tab_width != indentation.tab_width {
            self.relayout(|editor| editor.indentation = indentation);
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

    /// Меняет разрывы строк и ставит верх области просмотра на прежнее место текста.
    pub(super) fn keep_top(&mut self, change: impl FnOnce(&mut Self)) {
        let (top_position, row_part) = self.top_position();
        // Ряды высокой строки и пустые под строкой с местами текста не связаны: верх остаётся на том
        // же расстоянии от строки.
        let line = top_position.line;
        let row_in_line = (self.top.floor() as usize).saturating_sub(self.row_of(line));
        let has_text = !self.is_tall(line) && row_in_line <= self.breaks(line).len();
        let tall_row = if has_text { 0 } else { row_in_line };
        change(self);
        let top = (self.row_at(top_position) + tall_row) as f64 + row_part;
        self.top = top.min((self.rows() - 1) as f64);
    }

    /// Ширина переноса и ширина таба в ячейках.
    fn row_cells(&self) -> (usize, usize) {
        (self.wraps.width, self.indentation.tab_width)
    }

    /// Считает разрывы всех строк заново.
    fn rewrap_all(&mut self) {
        self.wraps.revision = self.buffer.revision();
        self.wraps.breaks_by_line.clear();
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
        // Первая и последняя задетая строка, в номерах после всех правок.
        let mut edited_lines: Option<(usize, usize)> = None;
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
            edited_lines = Some(match edited_lines {
                None => (start, new_end),
                Some((first, last)) => (
                    shift_line(first, false).min(start),
                    shift_line(last, true).max(new_end),
                ),
            });
            lines.retain_mut(|(line, _)| {
                let is_untouched = *line < start || *line > old_end;
                *line = shift_line(*line, false);

                is_untouched
            });
        }
        let Some((first, last)) = edited_lines else {
            return;
        };
        let last = last.min(self.buffer.line_count() - 1);
        let start = lines.partition_point(|entry| entry.0 < first);
        let end = lines.partition_point(|entry| entry.0 <= last);
        let mut new_breaks = Vec::new();
        let mut starts = Vec::new();
        for index in first..=last {
            let line_inlays = inlays_on_line(&self.inlays, index);
            push_breaks(
                &Cow::from(self.buffer.content(index)),
                row_cells,
                line_inlays,
                &mut starts,
            );
            if !starts.is_empty() {
                new_breaks.push((index, std::mem::take(&mut starts).into_boxed_slice()));
            }
        }
        lines.splice(start..end, new_breaks);
        self.wraps.recount();
    }

    /// Пересчитывает разрывы строк `lines`; верх области просмотра остаётся на том же месте текста.
    pub(super) fn rewrap_lines(&mut self, lines: &[usize]) {
        if self.wraps.width > 0 && !lines.is_empty() {
            self.keep_top(|editor| editor.replace_breaks(lines));
        }
    }

    fn replace_breaks(&mut self, lines: &[usize]) {
        let (mut starts, row_cells) = (Vec::new(), self.row_cells());
        for &line in lines
            .iter()
            .filter(|&&line| line < self.buffer.line_count())
        {
            let line_inlays = inlays_on_line(&self.inlays, line);
            push_breaks(
                &Cow::from(self.buffer.content(line)),
                row_cells,
                line_inlays,
                &mut starts,
            );
            let entries = &mut self.wraps.breaks_by_line;
            let entry_index = entries.binary_search_by_key(&line, |entry| entry.0);
            match (entry_index, starts.is_empty()) {
                (Ok(entry_index), true) => drop(entries.remove(entry_index)),
                (Ok(entry_index), false) => {
                    entries[entry_index].1 = std::mem::take(&mut starts).into_boxed_slice()
                }
                (Err(entry_index), false) => {
                    entries.insert(entry_index, (line, std::mem::take(&mut starts).into()))
                }
                (Err(_), true) => {}
            }
        }
        self.wraps.recount();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::super::{Command, Motion};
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

    /// Строки файла кончаются и одиночным `\r`, а большой текст переносят несколько потоков.
    #[test]
    fn every_line_of_a_large_text_is_wrapped_under_its_number() {
        for (name, line_break) in [("wrap-lf", "\n"), ("wrap-cr", "\r"), ("wrap-crlf", "\r\n")] {
            let mut text = String::new();
            for index in 0..60_000 {
                text.push_str(["раз два три", "abc", "", "\tab cd ef"][index % 4]);
                text.push_str(&"-".repeat(index % 7));
                text.push_str(line_break);
            }
            while text.len() < PARALLEL_SIZE {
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
}
