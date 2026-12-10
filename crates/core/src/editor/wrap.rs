//! Перенос длинных строк по ширине области: точки разрыва, отступ продолжения, ряды строк
//! с переносом и их пересчёт по правкам.

use ropey::RopeSlice;

use super::{Editor, Inlay, inlays::on_line};
use crate::buffer::Cursor;

/// Ширина таба в ячейках: таб тянется до ячейки, кратной ей.
pub const TAB_WIDTH: usize = 4;
/// Отступ продолжения строки сверх отступа самой строки, в ячейках.
const EXTRA: usize = 2;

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

/// Ячейка, до которой доходит символ `sign`, начатый в ячейке `cell` ряда.
fn step(sign: char, cell: usize) -> usize {
    match sign {
        '\t' => (cell / TAB_WIDTH + 1) * TAB_WIDTH,
        _ => cell + 1,
    }
}

fn blank(sign: char) -> bool {
    matches!(sign, ' ' | '\t')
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
/// `EXTRA`, но не больше половины ширины.
fn continuation_indent(line: RopeSlice, width: usize) -> usize {
    let own = (line.chars())
        .take_while(|&sign| blank(sign))
        .fold(0, |cell, sign| step(sign, cell));

    (own + EXTRA).min(width / 2)
}

/// Дописывает в `out` начала рядов продолжения строки `line` с подсказками `inlays` при ширине
/// `width` ячеек: ряд рвётся после последнего пробела, который в него поместился, а без пробела -
/// на символе, который не поместился. Пробел, не поместившийся в ряд, остаётся в его конце.
fn breaks(line: RopeSlice, width: usize, inlays: &[Inlay], out: &mut Vec<usize>) {
    if !inlays.is_empty() {
        return cell_breaks(line, (width, continuation_indent(line, width)), inlays, out);
    }
    let len = line.len_chars();
    // Короткая строка без табов не переносится: её не нужно проходить по символам.
    if len <= width && (len * TAB_WIDTH <= width || !line.chunks().any(|it| it.contains('\t'))) {
        return;
    }
    // Без табов символ - ячейка: ряд ищется по срезу, а не проходом по символам.
    if let Some(text) = line.as_str().filter(|text| !text.contains('\t')) {
        let own = text.bytes().take_while(|&byte| byte == b' ').count();
        let lead = (own + EXTRA).min(width / 2);
        return match text.is_ascii() {
            true => plain_breaks(text.as_bytes(), |&byte| byte == b' ', (width, lead), out),
            false => {
                let signs: Vec<char> = text.chars().collect();
                plain_breaks(&signs, |&sign| sign == ' ', (width, lead), out)
            }
        };
    }
    cell_breaks(line, (width, continuation_indent(line, width)), &[], out);
}

/// Ячеек от символа `range.start` строки `line` до символа `range.end` с подсказками `inlays`.
fn measure(line: RopeSlice, range: std::ops::Range<usize>, inlays: &[Inlay]) -> usize {
    let signs = range.clone().zip(line.slice(range).chars());

    signs.fold(0, |cell, (column, sign)| {
        step(sign, cell + inlay_cells(inlays, column))
    })
}

/// Ячеек под подсказками `inlays` перед символом `column`.
fn inlay_cells(inlays: &[Inlay], column: usize) -> usize {
    let at = (inlays.iter()).filter(|inlay| inlay.at.column == column);

    at.map(Inlay::cells).sum()
}

/// `breaks` проходом по символам строки `line` с табами или подсказками `inlays`: ряд меряется
/// в ячейках, подсказка идёт в ряд вместе с символом после неё.
// ponytail: таб после подсказки встаёт по ячейке с её шириной, а отрисовка - без неё; ряд с
// табом после подсказки может разойтись на ячейку-другую.
fn cell_breaks(
    line: RopeSlice,
    (width, lead): (usize, usize),
    inlays: &[Inlay],
    out: &mut Vec<usize>,
) {
    let (mut start, mut cell, mut room) = (0, 0, width.max(1));
    // Место после последнего пробела ряда за текстом строки и ячейка после него, был ли после
    // него таб, не поместившийся пробел.
    let (mut space, mut tabbed, mut hang, mut text) = (None, false, false, false);
    let mut column = 0;
    let mut visit = |sign: char| {
        if hang && !blank(sign) {
            out.push(column);
            (start, cell, room, space, hang) = (column, 0, (width - lead).max(1), None, false);
        }
        let own = inlay_cells(inlays, column);
        cell += own;
        loop {
            let next = step(sign, cell);
            if next <= room || column == start {
                cell = next;
                break;
            }
            if blank(sign) {
                (cell, hang) = (next, true);
                break;
            }
            let (at, from) = space.take().unwrap_or((column, cell - own));
            out.push(at);
            (start, room) = (at, (width - lead).max(1));
            // Табы после разрыва встают по ячейкам нового ряда: ряд меряется заново.
            cell = match tabbed {
                true => measure(line, at..column, inlays) + own,
                false => cell - from,
            };
        }
        text |= !blank(sign);
        tabbed |= sign == '\t';
        if blank(sign) && text && !hang {
            (space, tabbed) = (Some((column + 1, cell)), false);
        }
        column += 1;
    };
    // Кусок только из ASCII проходится по байтам: так быстрее, чем по символам.
    for chunk in line.chunks() {
        match chunk.is_ascii() {
            true => chunk.bytes().for_each(|byte| visit(char::from(byte))),
            false => chunk.chars().for_each(&mut visit),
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
    pub fn top_place(&self) -> (Cursor, f64) {
        let row = self.top.floor() as usize;
        let line = self.line_at(row);
        let piece = row - self.row_of(line);
        let column = match piece.checked_sub(1) {
            Some(piece) => self.breaks(line).get(piece).copied().unwrap_or(0),
            None => 0,
        };

        (Cursor { line, column }, self.top.fract())
    }

    /// Ряд экрана, в котором стоит место `cursor`.
    pub fn row_at(&self, cursor: Cursor) -> usize {
        self.row_of(cursor.line) + self.piece(cursor)
    }

    /// Номер ряда строки, в котором стоит место `cursor`: ноль - первый ряд.
    fn piece(&self, cursor: Cursor) -> usize {
        (self.breaks(cursor.line)).partition_point(|&at| at <= cursor.column)
    }

    /// Колонка места `cursor` от начала его ряда на экране, в символах, с отступом продолжения:
    /// к ней курсор стремится при движении по рядам.
    pub fn row_column(&self, cursor: Cursor) -> usize {
        match self.piece(cursor) {
            0 => cursor.column,
            piece => {
                let start = self.breaks(cursor.line)[piece - 1];

                cursor.column - start + self.continuation_indent(cursor.line)
            }
        }
    }

    /// Место в ряду `piece` строки `line`, ближайшее к колонке `goal` от начала ряда на экране.
    /// В ряду, за которым идёт продолжение, курсор не встаёт после его последнего символа: там
    /// он стоял бы уже в начале следующего ряда.
    pub(super) fn in_piece(&self, line: usize, piece: usize, goal: usize) -> usize {
        let breaks = self.breaks(line);
        let piece = piece.min(breaks.len());
        let (start, lead) = match piece {
            0 => (0, 0),
            piece => (breaks[piece - 1], self.continuation_indent(line)),
        };
        let end = breaks.get(piece).map_or(self.len(line), |&at| at - 1);

        (start + goal.saturating_sub(lead)).min(end)
    }

    /// Начало (`end` - конец) ряда, в котором стоит место `cursor`; уже стоящее там - начало
    /// (конец) строки.
    pub(super) fn row_edge(&self, cursor: Cursor, end: bool) -> usize {
        let breaks = self.breaks(cursor.line);
        let piece = self.piece(cursor);
        let edge = match end {
            true => breaks
                .get(piece)
                .map_or(self.len(cursor.line), |&at| at - 1),
            false => piece.checked_sub(1).map_or(0, |piece| breaks[piece]),
        };
        match (edge == cursor.column, end) {
            (true, true) => self.len(cursor.line),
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
        let (place, part) = self.top_place();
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
            // Строка: номер, первый символ, число символов, есть ли таб.
            let (mut line, mut begin, mut len, mut tab) = (0, 0, 0, false);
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
                    finish(line, begin, whole, tab || part.contains('\t'));
                    (line, begin) = (line + 1, begin + whole + 1);
                    (len, tab, part) = (0, false, next);
                }
                (len, tab) = (len + part.chars().count(), tab || part.contains('\t'));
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
            cell_breaks(rope.slice(..), lead, &[], &mut cells);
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
        let at = |column| Cursor { line: 1, column };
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
        editor.apply(Command::Tall {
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
            let cursor = Cursor { line, column };
            editor.apply(Command::Place {
                cursor,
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
        editor.apply(Command::Place {
            cursor: Cursor { line: 1, column: 0 },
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

            (editor.cursor().line, editor.cursor().column)
        };
        editor.apply(Command::Place {
            cursor: Cursor { line: 1, column: 7 },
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
        editor.apply(Command::Place {
            cursor: Cursor { line: 1, column: 1 },
            select: false,
        });
        assert!(editor.apply(Command::CaretLine(1)));
        let carets: Vec<_> = editor.carets().map(|(cursor, _)| cursor.column).collect();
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
        assert!(!editor.apply(Command::Shift(3.0)));
    }

    /// Замер на файле в 300 000 строк, каждая десятая - длинная:
    /// `cargo test --release -p pepe-core -- --ignored --nocapture wrap_speed`.
    #[test]
    #[ignore]
    fn wrap_speed() {
        use std::time::Instant;
        let mut text = String::new();
        for index in 0..300_000 {
            match index % 10 {
                0 => text.push_str(&"    $value = call($argument, 'строка', 42); ".repeat(5)),
                _ => text.push_str("    $short = line($index);"),
            }
            text.push('\n');
        }
        let mut editor = Editor::new(buffer("wrap-speed", &text));
        let time = |what: &str, editor: &mut Editor, command| {
            let start = Instant::now();
            editor.apply(command);
            println!("{what}: {:?}", start.elapsed());
        };
        time("включение", &mut editor, Command::Wrap(100));

        time("смена ширины", &mut editor, Command::Wrap(80));
        editor.apply(Command::Scroll(150_000.0));
        let start = Instant::now();
        for step in 0..100 {
            editor.apply(Command::Scroll(1.0));
            let first = editor.top() as usize + step;
            for row in first..first + 60 {
                let line = editor.line_at(row);
                std::hint::black_box(editor.row_of(line) + editor.breaks(line).len());
            }
        }
        println!("кадр прокрутки, 60 рядов: {:?}", start.elapsed() / 100);
        let cursor = Cursor {
            line: 150_000,
            column: 4,
        };
        editor.apply(Command::Place {
            cursor,
            select: false,
        });
        time("набор буквы", &mut editor, Command::Type("x".into()));
        time(
            "вставка строк",
            &mut editor,
            Command::Insert("a\nb\n".into()),
        );
        time("выключение", &mut editor, Command::Wrap(0));
    }
}
