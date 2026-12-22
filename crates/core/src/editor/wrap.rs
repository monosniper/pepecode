//! Перенос длинных строк по ширине области: точки разрыва, отступ продолжения, ряды строк
//! с переносом и их пересчёт по правкам.

use std::borrow::Cow;

use ropey::RopeSlice;

use super::{Editor, Inlay, inlays::on_line};
use crate::buffer::TextPosition;
use crate::cells::{self, TAB_WIDTH};

/// Отступ продолжения строки сверх отступа самой строки, в ячейках.
const CONTINUATION_INDENT: usize = 2;

/// Перенесённые строки при ширине `width` ячеек (ноль - перенос выключен): номер строки
/// и начала её рядов продолжения, по порядку строк; `before` - число рядов продолжения строк
/// до каждой из них, с итогом в конце.
#[derive(Default)]
pub(super) struct LineWraps {
    pub(super) width: usize,
    /// Номер текста, по которому посчитаны разрывы.
    revision: u64,
    lines: Vec<(usize, Box<[usize]>)>,
    before: Vec<usize>,
}

impl LineWraps {
    /// Начала рядов продолжения строки `line`.
    pub(super) fn breaks(&self, line: usize) -> &[usize] {
        (self.lines.binary_search_by_key(&line, |entry| entry.0))
            .map_or(&[], |at| &self.lines[at].1)
    }

    /// Рядов продолжения у строк до `line`.
    pub(super) fn extra_before(&self, line: usize) -> usize {
        let at = self.lines.partition_point(|entry| entry.0 < line);

        self.before.get(at).copied().unwrap_or(0)
    }

    fn count(&mut self) {
        let mut sum = 0;
        self.before.clear();
        self.before.push(0);
        for (_, breaks) in &self.lines {
            sum += breaks.len();
            self.before.push(sum);
        }
    }
}

fn is_blank(sign: &str) -> bool {
    matches!(sign, " " | "\t")
}

/// Строка без завершающего перевода строки.
fn without_newline(line: RopeSlice) -> RopeSlice {
    let mut len = line.len_chars();
    while len > 0 && matches!(line.char(len - 1), '\n' | '\r') {
        len -= 1;
    }

    line.slice(..len)
}

/// Отступ рядов продолжения строки `line` в ячейках при ширине `width`: отступ строки и ещё
/// `CONTINUATION_INDENT`, но не больше половины ширины.
fn continuation_indent(line: RopeSlice, width: usize) -> usize {
    let own = (line.chars())
        .take_while(|&sign| matches!(sign, ' ' | '\t'))
        .fold(0, |cell, sign| {
            cells::cell_after(sign.encode_utf8(&mut [0; 4]), cell)
        });

    (own + CONTINUATION_INDENT).min(width / 2)
}

/// Дописывает в `out` начала рядов продолжения строки `line` с подсказками `inlays` при ширине
/// `width` ячеек: ряд рвётся после последнего пробела, который в него поместился, а без пробела -
/// на графеме, которая не поместилась. Пробел, не поместившийся в ряд, остаётся в его конце.
fn breaks(line: RopeSlice, width: usize, inlays: &[Inlay], out: &mut Vec<usize>) {
    let lead = || continuation_indent(line, width);
    if !inlays.is_empty() {
        return cell_breaks(&Cow::from(line), (width, lead()), inlays, out);
    }
    let len = line.len_chars();
    // Короткая строка не переносится: графема не шире таба, а без табов и не из ASCII символ -
    // ячейка; такую строку не нужно проходить по графемам.
    let plain = || !(line.chunks()).any(|it| it.contains('\t') || !it.is_ascii());
    if len <= width && (len * TAB_WIDTH <= width || plain()) {
        return;
    }
    // Строка из ASCII без табов: символ - ячейка, ряд ищется по срезу.
    if let Some(text) = line
        .as_str()
        .filter(|text| text.is_ascii() && !text.contains('\t'))
    {
        let own = text.bytes().take_while(|&byte| byte == b' ').count();
        let lead = (own + CONTINUATION_INDENT).min(width / 2);
        return plain_breaks(text.as_bytes(), |&byte| byte == b' ', (width, lead), out);
    }
    cell_breaks(&Cow::from(line), (width, lead()), &[], out);
}

/// Ячеек от графемы с символа `from` строки `text` до её конца с подсказками `inlays`.
fn measure(text: &str, from: usize, inlays: &[Inlay]) -> usize {
    let signs = cells::graphemes(text, 0).filter(|sign| sign.column >= from);

    signs.fold(0, |cell, sign| {
        cells::cell_after(sign.text, cell + inlay_cells(inlays, &sign))
    })
}

/// Ячеек под подсказками `inlays` перед графемой `sign`.
fn inlay_cells(inlays: &[Inlay], sign: &cells::Grapheme) -> usize {
    let range = sign.column..sign.next();
    let at = (inlays.iter()).filter(|inlay| range.contains(&inlay.at.column));

    at.map(Inlay::cells).sum()
}

/// `breaks` проходом по графемам строки `text` с табами, широкими символами или подсказками
/// `inlays`: ряд меряется в ячейках, подсказка идёт в ряд вместе с графемой после неё.
// Ограничение: таб после подсказки встаёт по ячейке с её шириной, а отрисовка - без неё; ряд с
// табом после подсказки может разойтись на ячейку-другую.
fn cell_breaks(text: &str, (width, lead): (usize, usize), inlays: &[Inlay], out: &mut Vec<usize>) {
    let (mut start, mut cell, mut room) = (0, 0, width.max(1));
    // Место после последнего пробела ряда за текстом строки и ячейка после него, был ли после
    // него таб, не поместившийся пробел.
    let (mut space, mut tabbed, mut hang, mut words) = (None, false, false, false);
    for sign in cells::graphemes(text, 0) {
        let (column, glyph) = (sign.column, sign.text);
        if hang && !is_blank(glyph) {
            out.push(column);
            (start, cell, room, space, hang) = (column, 0, (width - lead).max(1), None, false);
        }
        let own = inlay_cells(inlays, &sign);
        cell += own;
        loop {
            let next = cells::cell_after(glyph, cell);
            if next <= room || column == start {
                cell = next;
                break;
            }
            if is_blank(glyph) {
                (cell, hang) = (next, true);
                break;
            }
            let (at, from) = space.take().unwrap_or((column, cell - own));
            out.push(at);
            (start, room) = (at, (width - lead).max(1));
            // Табы после разрыва встают по ячейкам нового ряда: ряд меряется заново.
            cell = match tabbed {
                true => measure(&text[..sign.byte], at, inlays) + own,
                false => cell - from,
            };
        }
        words |= !is_blank(glyph);
        tabbed |= glyph == "\t";
        if is_blank(glyph) && words && !hang {
            (space, tabbed) = (Some((sign.next(), cell)), false);
        }
    }
}

/// `breaks` для строки без табов `text` (байты строки из ASCII или символы), где `blank` -
/// пробел.
fn plain_breaks<T>(
    text: &[T],
    blank: impl Fn(&T) -> bool,
    (width, lead): (usize, usize),
    out: &mut Vec<usize>,
) {
    let blank = &blank;
    let Some(words) = text.iter().position(|byte| !blank(byte)) else {
        return;
    };
    let (mut start, mut room) = (0, width.max(1));
    while text.len() - start > room {
        let end = start + room;
        let at = match blank(&text[end]) {
            // Не поместившиеся пробелы висят в конце ряда.
            true => match text[end..].iter().position(|byte| !blank(byte)) {
                Some(after) => end + after,
                None => return,
            },
            false => (text[start.max(words)..end].iter().rposition(blank))
                .map_or(end, |space| start.max(words) + space + 1),
        };
        out.push(at);
        (start, room) = (at, (width - lead).max(1));
    }
}

impl Editor {
    /// Ширина переноса строк в ячейках; ноль - строки не переносятся.
    pub fn wrap_width(&self) -> usize {
        self.wraps.width
    }

    /// Номера первых символов рядов продолжения строки `line`; пусто - строка в один ряд
    /// или высокая строка.
    pub fn breaks(&self, line: usize) -> &[usize] {
        match self.is_tall(line) {
            true => &[],
            false => self.wraps.breaks(line),
        }
    }

    /// Отступ рядов продолжения строки `line` в ячейках.
    pub fn continuation_indent(&self, line: usize) -> usize {
        continuation_indent(self.buffer.content(line), self.wraps.width)
    }

    /// Верх области просмотра местом текста: начало первого видимого ряда и доля ряда,
    /// на которую область сдвинута ниже него.
    pub fn top_position(&self) -> (TextPosition, f64) {
        let row = self.top.floor() as usize;
        let line = self.line_at(row);
        let piece = row - self.row_of(line);
        let column = match piece.checked_sub(1) {
            Some(piece) => self.breaks(line).get(piece).copied().unwrap_or(0),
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
        (self.breaks(position.line)).partition_point(|&at| at <= position.column)
    }

    /// Ячейка места `position` от начала его ряда на экране, с отступом продолжения: к ней курсор
    /// стремится при движении по рядам. Табы ряда продолжения отсчитаны от его начала.
    pub fn row_column(&self, position: TextPosition) -> usize {
        let (start, lead) = match self.row_in_line(position) {
            0 => (0, 0),
            piece => (
                self.breaks(position.line)[piece - 1],
                self.continuation_indent(position.line),
            ),
        };

        cells::advance(
            &self.buffer.line(position.line, start..position.column),
            lead,
        )
    }

    /// Ячейка места `position` от начала строки, без подсказок: колонка для людей.
    pub fn cell_column(&self, position: TextPosition) -> usize {
        cells::advance(&self.buffer.line(position.line, 0..position.column), 0)
    }

    /// Место в ряду `piece` строки `line` у ячейки `goal` от начала ряда на экране: за последней
    /// графемой, целиком лежащей левее неё. В ряду, за которым идёт продолжение, курсор не
    /// встаёт после его последней графемы: там он стоял бы уже в начале следующего ряда.
    pub(super) fn column_in_piece(&self, line: usize, piece: usize, goal: usize) -> usize {
        let breaks = self.breaks(line);
        let piece = piece.min(breaks.len());
        let (start, lead) = match piece {
            0 => (0, 0),
            piece => (breaks[piece - 1], self.continuation_indent(line)),
        };
        let end = (breaks.get(piece)).map_or(self.len(line), |&at| {
            self.grapheme_boundary(line, at - 1, false)
        });
        // Ограничение: ряд смотрится на 256 символов дальше ячейки цели; в строке из одних
        // комбинирующих символов курсор встанет левее цели.
        let reach = end.min(start + goal.saturating_sub(lead) + 256);
        let text = self.buffer.line(line, start..reach);
        let fit = cells::graphemes(&text, lead).take_while(|sign| sign.end <= goal);

        fit.last()
            .map_or(start, |sign| start + sign.next())
            .min(end)
    }

    /// Начало (`end` - конец) ряда, в котором стоит место `position`; уже стоящее там - начало
    /// (конец) строки.
    pub(super) fn row_edge(&self, position: TextPosition, end: bool) -> usize {
        let breaks = self.breaks(position.line);
        let piece = self.row_in_line(position);
        let edge = match end {
            true => (breaks.get(piece)).map_or(self.len(position.line), |&at| {
                self.grapheme_boundary(position.line, at - 1, false)
            }),
            false => piece.checked_sub(1).map_or(0, |piece| breaks[piece]),
        };
        match (edge == position.column, end) {
            (true, true) => self.len(position.line),
            (true, false) => 0,
            (false, _) => edge,
        }
    }

    /// Переносит строки по ширине `width` ячеек (ноль - без переноса). Верх области просмотра
    /// остаётся на том же месте текста. Возвращает, сменилась ли ширина.
    pub(super) fn wrap(&mut self, width: usize) -> bool {
        if width == self.wraps.width {
            return false;
        }
        let (place, part) = self.top_position();
        self.wraps.width = width;
        self.rewrap_all();
        if width > 0 {
            self.left = 0.0;
        }
        let top = self.row_at(place) as f64 + part;
        self.top = top.min((self.rows() - 1) as f64);

        true
    }

    /// Разрывы всех строк заново. Текст проходится кусками: строка, которая заведомо
    /// помещается, не достаётся из буфера по номеру.
    fn rewrap_all(&mut self) {
        let width = self.wraps.width;
        self.wraps.revision = self.buffer.revision();
        self.wraps.lines.clear();
        if width > 0 {
            // Строка: номер, первый символ, число символов, есть ли таб или символ не из ASCII:
            // символ шире ячейки.
            let (mut line, mut begin, mut len, mut tab) = (0, 0, 0, false);
            let wide = |part: &str| part.contains('\t') || !part.is_ascii();
            let mut found = Vec::new();
            let (text, inlays) = (&self.buffer.text, &self.inlays);
            let mut finish = |line: usize, begin: usize, len: usize, tab: bool| {
                let own = on_line(inlays, line);
                if len > width || (tab && len * TAB_WIDTH > width) || !own.is_empty() {
                    breaks(
                        without_newline(text.slice(begin..begin + len)),
                        width,
                        own,
                        &mut found,
                    );
                }
                if !found.is_empty() {
                    let breaks = std::mem::take(&mut found).into_boxed_slice();
                    self.wraps.lines.push((line, breaks));
                }
            };
            for chunk in text.chunks() {
                let mut parts = chunk.split('\n');
                let mut part = parts.next().unwrap_or_default();
                for next in parts {
                    let whole = len + part.chars().count();
                    finish(line, begin, whole, tab || wide(part));
                    (line, begin) = (line + 1, begin + whole + 1);
                    (len, tab, part) = (0, false, next);
                }
                (len, tab) = (len + part.chars().count(), tab || wide(part));
            }
            finish(line, begin, len, tab);
        }
        self.wraps.count();
    }

    /// Разрывы после правок текста: пересчитываются только строки, задетые правками.
    pub(super) fn rewrap(&mut self) {
        let revision = self.buffer.revision();
        let old = std::mem::replace(&mut self.wraps.revision, revision);
        if old == revision || self.wraps.width == 0 {
            return;
        }
        let Some(changes) = self.buffer.changes_since(old) else {
            return self.rewrap_all();
        };
        let lines = &mut self.wraps.lines;
        // Задетые строки в номерах после всех правок.
        let mut dirty: Option<(usize, usize)> = None;
        for change in changes {
            let (start, old_end, new_end) =
                (change.start.line, change.old_end.line, change.new_end.line);
            let moved = new_end as isize - old_end as isize;
            let place = |line: usize, high: bool| match line {
                line if line < start => line,
                line if line > old_end => line.saturating_add_signed(moved),
                _ if high => new_end,
                _ => start,
            };
            dirty = Some(match dirty {
                None => (start, new_end),
                Some((low, high)) => (place(low, false).min(start), place(high, true).max(new_end)),
            });
            lines.retain_mut(|(line, _)| {
                let kept = *line < start || *line > old_end;
                *line = place(*line, false);

                kept
            });
        }
        let Some((low, high)) = dirty else {
            return;
        };
        let high = high.min(self.buffer.line_count() - 1);
        let from = lines.partition_point(|entry| entry.0 < low);
        let to = lines.partition_point(|entry| entry.0 <= high);
        let mut fresh = Vec::new();
        let mut found = Vec::new();
        for index in low..=high {
            let own = on_line(&self.inlays, index);
            breaks(
                self.buffer.content(index),
                self.wraps.width,
                own,
                &mut found,
            );
            if !found.is_empty() {
                fresh.push((index, std::mem::take(&mut found).into_boxed_slice()));
            }
        }
        lines.splice(from..to, fresh);
        self.wraps.count();
    }

    /// Разрывы строк `lines` заново.
    pub(super) fn rewrap_lines(&mut self, lines: &[usize]) {
        if self.wraps.width == 0 || lines.is_empty() {
            return;
        }
        let mut found = Vec::new();
        for &line in lines
            .iter()
            .filter(|&&line| line < self.buffer.line_count())
        {
            let own = on_line(&self.inlays, line);
            breaks(self.buffer.content(line), self.wraps.width, own, &mut found);
            let entries = &mut self.wraps.lines;
            let at = entries.binary_search_by_key(&line, |entry| entry.0);
            match (at, found.is_empty()) {
                (Ok(at), true) => drop(entries.remove(at)),
                (Ok(at), false) => entries[at].1 = std::mem::take(&mut found).into_boxed_slice(),
                (Err(at), false) => entries.insert(at, (line, std::mem::take(&mut found).into())),
                (Err(_), true) => {}
            }
        }
        self.wraps.count();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Command, Motion};
    use super::*;
    use crate::buffer::tests::buffer;

    fn split(text: &str, width: usize) -> Vec<usize> {
        let rope = ropey::Rope::from_str(text);
        let mut out = Vec::new();
        breaks(rope.slice(..), width, &[], &mut out);

        out
    }

    #[test]
    fn line_breaks_after_the_last_space_that_fits_else_inside_the_word() {
        assert_eq!(split("коротко", 10), []);
        // "раз два " - восемь ячеек, "три" не помещается.
        assert_eq!(split("раз два три", 10), [8]);
        assert_eq!(split("abcdefghijkl", 5), [5, 8, 11]);
        // Пробел, не поместившийся в ряд, висит в его конце.
        assert_eq!(split("abcde fgh", 5), [6]);
        // Ряды продолжения уже на отступ строки и ещё два.
        assert_eq!(split("  aaaa bbbb cccc", 8), [7, 12]);
        // Таб тянется до своей ячейки: "\t\tab" занимает десять ячеек; в отступе ряд не рвётся.
        assert_eq!(split("\t\tab", 9), [3]);
        // Пробелы в конце строки нового ряда не дают.
        assert_eq!(split("abcde   ", 5), []);
    }

    #[test]
    fn wide_signs_take_two_cells_of_a_row_and_are_never_split() {
        // "漢漢" - четыре ячейки, третий не помещается; ряд продолжения - три ячейки.
        assert_eq!(split("漢漢漢漢", 5), [2, 3]);
        // Семья из пяти символов - одна графема в две ячейки.
        assert_eq!(split("ab👨\u{200d}👩\u{200d}👧cd", 3), [2, 7]);
        // Комбинирующий символ ячейки не занимает.
        assert_eq!(split("e\u{301}e\u{301}e\u{301}", 3), []);
    }

    #[test]
    fn plain_lines_break_as_any_other() {
        let words = ["a", "bb", "ccc", "dddddddd", " ", "  "];
        let mut seed = 7usize;
        for _ in 0..2000 {
            let mut text = String::new();
            for _ in 0..seed % 30 {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                text.push_str(words[(seed >> 33) % 6]);
            }
            let width = 3 + (seed >> 40) % 12;
            let rope = ropey::Rope::from_str(&text);
            let lead = (width, continuation_indent(rope.slice(..), width));
            let (mut plain, mut cells) = (Vec::new(), Vec::new());
            plain_breaks(text.as_bytes(), |&byte| byte == b' ', lead, &mut plain);
            cell_breaks(&text, lead, &[], &mut cells);
            assert_eq!(plain, cells, "{text:?} {width}");
        }
    }

    #[test]
    fn continuation_is_indented_by_the_line_and_a_little_more() {
        let rope = ropey::Rope::from_str("\t  x");
        assert_eq!(continuation_indent(rope.slice(..), 40), 8);
        assert_eq!(continuation_indent(rope.slice(..), 10), 5);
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
        let at = |column| TextPosition { line: 1, column };
        assert_eq!(
            [0, 3, 4, 8, 11].map(|column| editor.row_at(at(column))),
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
        let place = |editor: &mut Editor, line, column| {
            let caret_position = TextPosition { line, column };
            editor.apply(Command::SetCaret {
                caret_position,
                select: false,
            });
        };
        place(&mut editor, 1, 1);
        editor.apply(Command::Insert("\nxxxx yyyy zzzz".into()));
        assert_eq!(editor.breaks(2), [5, 10]);
        assert_eq!(editor.breaks(3), [5]);
        assert_eq!(editor.rows(), 8);
        editor.apply(Command::Undo);
        assert_eq!((editor.breaks(2), editor.rows()), (&[5][..], 5));
        place(&mut editor, 0, 0);
        editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 1, column: 0 },
            select: true,
        });
        editor.apply(Command::Delete(Motion::Right));
        assert_eq!(editor.breaks(0), []);
        assert_eq!((editor.breaks(1), editor.rows()), (&[5][..], 3));
        // Без переноса рядов столько же, сколько строк.
        editor.apply(Command::Wrap(0));
        assert_eq!(editor.rows(), 2);
    }

    #[test]
    fn cursor_walks_rows_of_a_wrapped_line_keeping_its_place_on_screen() {
        // Ширина 12: "    aaa bbb ccc ddd" рвётся на "    aaa bbb " | "ccc " | "ddd", отступ
        // продолжения 6.
        let mut editor = wrapped("x\n    aaa bbb ccc ddd\ny", 12);
        assert_eq!(editor.breaks(1), [12, 16]);
        let moved = |editor: &mut Editor, motion| {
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
        assert_eq!(moved(&mut editor, Motion::Lines(1)), (1, 13));
        assert_eq!(moved(&mut editor, Motion::Lines(1)), (1, 17));
        assert_eq!(moved(&mut editor, Motion::Lines(1)), (2, 1));
        assert_eq!(moved(&mut editor, Motion::Lines(-1)), (1, 17));
        // Home и End - сначала к краю ряда, потом к краю строки.
        assert_eq!(moved(&mut editor, Motion::LineStart), (1, 16));
        assert_eq!(moved(&mut editor, Motion::LineStart), (1, 0));
        assert_eq!(moved(&mut editor, Motion::LineEnd), (1, 11));
        assert_eq!(moved(&mut editor, Motion::LineEnd), (1, 19));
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
