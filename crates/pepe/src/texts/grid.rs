//! Раскладка видимых рядов: колонки слева, окно строки, место символа и символ под точкой.

use std::sync::Arc;

use pepe_core::{Editor, TextPosition};
use pepe_ui::draw::{
    DocBlock, Face, Fonts, Line, TextDecorations, UiStyle,
    code::{
        NOTE_MIN, digits, folded_lines_label, grapheme_start, gutter_width, inlays_between,
        note_left, seek_line,
    },
    work_counts::{CountedLayout, count_layout},
};

use super::view::{Grid, Row};
use crate::{
    exec::view::{Point, Rect},
    widget::scrollbar,
};

/// Окно непереносимой строки кончается и начинается на ячейке, кратной этому: табы считаются так
/// же, как от начала строки, а сдвиг вбок в пределах шага не раскладывает строку заново.
const WINDOW_STEP: usize = 64;

impl Grid {
    fn new(editor: &Editor, left: f64, style: &UiStyle, fonts: &Fonts) -> Self {
        let cell = fonts.cell(style.scale);

        Grid {
            cell,
            gutter: gutter_width(digits(editor), style.scale.ui, cell),
            shift: (left as f32 * cell).round(),
            line: style.line(),
        }
    }

    /// Сколько символов помещается правее номеров строк в области шириной `width`.
    pub(super) fn columns(&self, width: usize) -> f64 {
        f64::from((width as f32 - self.gutter) / self.cell).max(1.0)
    }
}

/// Область текста, в которой раскладываются ряды.
pub(super) struct RowLayout<'a> {
    pub(super) editor: &'a Editor,
    /// Верх в рядах.
    pub(super) top: f64,
    pub(super) grid: Grid,
    pub(super) style: &'a UiStyle,
    pub(super) fonts: &'a Fonts,
    pub(super) width: usize,
}

impl<'a> RowLayout<'a> {
    pub(super) fn new(
        editor: &'a Editor,
        (left, top): (f64, f64),
        (style, fonts): (&'a UiStyle, &'a Fonts),
        width: usize,
    ) -> Self {
        count_layout(CountedLayout::CodeRows);

        RowLayout {
            grid: Grid::new(editor, left, style, fonts),
            editor,
            top,
            style,
            fonts,
            width,
        }
    }

    /// Граница символа `column` ряда от левого края области.
    pub(super) fn char_edge(&self, row: &Row, column: usize) -> f32 {
        self.grid.gutter + row.continuation_indent - self.grid.shift + row.char_edge(column)
    }

    /// Ряд - конец своей строки.
    pub(super) fn is_line_end(&self, row: &Row) -> bool {
        row.last && self.editor.buffer().line_len(row.line) <= row.to
    }

    /// Докблок, который рисуется оформленным на месте строки `line`.
    pub(super) fn doc<'d>(&self, decor: &'d TextDecorations, line: usize) -> Option<&'d DocBlock> {
        let docs = &decor.docs;
        let at = docs.binary_search_by_key(&line, |block| block.head).ok()?;

        self.editor.is_tall(line).then(|| &docs[at])
    }

    /// Подпись после конца ряда `row`, укороченная до полосы прокрутки области шириной `width`, и
    /// её место; при месте меньше `NOTE_MIN` символов её нет.
    pub(super) fn note(
        &self,
        decor: &TextDecorations,
        row: &Row,
        width: usize,
    ) -> Option<(Arc<Line>, (f32, i32))> {
        let (_, text) = decor
            .line_end_note
            .as_ref()
            .filter(|note| note.0 == row.line)?;
        if !self.is_line_end(row) || self.doc(decor, row.line).is_some() {
            return None;
        }
        let (style, grid) = (self.style, self.grid);
        let more = folded_lines_label(self.editor, row.line);
        let end = self.char_edge(row, usize::MAX);
        let left = note_left(end, grid.cell, more.as_deref(), style.scale.ui);
        let room = scrollbar::left_edge(width, style.scale) as f32 - left;
        if room < NOTE_MIN * grid.cell {
            return None;
        }
        let line = self.fonts.fit(Face::Caption, text, room, style.scale);
        let top = style.scale.centered(Face::Caption, row.top, grid.line);

        Some((line, (left, top)))
    }

    /// Ряды области высотой `height`: свёрнутые строки пропущены, высокая
    /// строка - один ряд.
    pub(super) fn rows(&self, height: usize) -> Vec<Row> {
        let (first, hidden) = self.origin();
        let last = first + (height + hidden).div_ceil(self.grid.line);
        let last = last.min(self.editor.rows());
        let mut rows: Vec<Row> = Vec::with_capacity(last.saturating_sub(first));
        for row in first..last {
            let (line, piece) = self.locate_row(row);
            let known = |it: &Row| (it.line, it.row_in_line) == (line, piece);
            if !rows.last().is_some_and(known) {
                rows.push(self.row(line, piece, (first, hidden)));
            }
        }

        rows
    }

    /// Первый видимый ряд и его часть в точках, ушедшая за верхний край.
    fn origin(&self) -> (usize, usize) {
        let offset = (self.top * self.grid.line as f64).round() as usize;

        (offset / self.grid.line, offset % self.grid.line)
    }

    /// Строка ряда `row` и номер ряда в ней.
    fn locate_row(&self, row: usize) -> (usize, usize) {
        let line = self.editor.line_at(row);
        let piece = row - self.editor.row_of(line);

        (line, piece.min(self.editor.breaks(line).len()))
    }

    fn row(&self, line: usize, piece: usize, (first, hidden): (usize, usize)) -> Row {
        let (editor, grid) = (self.editor, self.grid);
        let buffer = editor.buffer();
        let breaks = editor.breaks(line);
        let start = piece.checked_sub(1).map_or(0, |at| breaks[at]);
        let end = breaks.get(piece).copied();
        let end = end.unwrap_or_else(|| buffer.line_len(line));
        let (from, from_cell, to) = match editor.wrap_width() > 0 {
            true => (start, 0, end),
            false => self.window(line),
        };
        let text = buffer.line(line, from..to);
        let laid = self.fonts.lay(Face::Code, &text, self.style.scale);
        let laid = match inlays_between(editor, line, from, to) {
            [] => laid,
            inlays => Arc::new(laid.spread(from, inlays, grid.cell)),
        };
        let top = (editor.row_of(line) + piece) as i64 - first as i64;

        Row {
            line,
            row_in_line: piece,
            start,
            end,
            last: piece == breaks.len(),
            top: (top * grid.line as i64 - hidden as i64) as i32,
            continuation_indent: match piece {
                0 => 0.0,
                _ => editor.continuation_indent(line) as f32 * grid.cell,
            },
            from,
            to,
            first_char_x: from_cell as f32 * grid.cell,
            laid,
        }
    }

    /// Видимое окно строки `line` без переноса: первый символ, его ячейка и конец.
    fn window(&self, line: usize) -> (usize, usize, usize) {
        let Grid { cell, shift, .. } = self.grid;
        let start = (shift / cell) as usize;
        let end = ((shift + self.width as f32) / cell).ceil() as usize;
        let (from, before) = seek_line(self.editor, line, start / WINDOW_STEP * WINDOW_STEP);
        let limit = end.next_multiple_of(WINDOW_STEP) - before.min(end);

        (from, before, from + limit)
    }

    /// Ряд под точкой `at` области `place` и место точки от начала его окна.
    fn row_at_point(&self, at: Point, place: Rect) -> (Row, f32) {
        let (first, hidden) = self.origin();
        let down = (at.y - place.y).max(0.0) as usize + hidden;
        let row = (first + down / self.grid.line).min(self.editor.rows() - 1);
        let (line, piece) = self.locate_row(row);
        let row = self.row(line, piece, (first, hidden));
        let Grid { gutter, shift, .. } = self.grid;
        let x = ((at.x - place.x) as f32).max(gutter) - gutter - row.continuation_indent + shift
            - row.first_char_x;

        (row, x)
    }

    /// Ряд на высоте `down` от верха области; ниже текста рядов нет.
    pub(super) fn row_at_height(&self, down: f64) -> Option<Row> {
        let (first, hidden) = self.origin();
        let row = first + (down.max(0.0) as usize + hidden) / self.grid.line;
        let (line, piece) = (row < self.editor.rows()).then(|| self.locate_row(row))?;

        Some(self.row(line, piece, (first, hidden)))
    }

    /// Подсказка окна `row` под местом `x`: символ, перед которым она стоит.
    fn inlay(&self, row: &Row, x: f32) -> Option<usize> {
        let inlays = inlays_between(self.editor, row.line, row.from, row.to);

        inlays.iter().find_map(|inlay| {
            let right = *row.laid.stops().get(inlay.at.column - row.from)?;
            let left = right - inlay.cells() as f32 * self.grid.cell;

            (left..right).contains(&x).then_some(inlay.at.column)
        })
    }

    /// Ближайшая к точке граница между символами. Щелчок по подсказке - символ после неё; конец
    /// ряда, за которым идёт продолжение строки, - уже начало следующего ряда.
    pub(super) fn caret_position_at(&self, at: Point, place: Rect) -> TextPosition {
        let (row, x) = self.row_at_point(at, place);
        let line = row.line;
        if let Some(column) = self.inlay(&row, x) {
            return TextPosition { line, column };
        }
        let stops = row.laid.stops();
        let right = stops.partition_point(|&stop| stop < x);
        let column = match (right.checked_sub(1), stops.get(right)) {
            (Some(left), Some(stop)) if x - stops[left] < stop - x => left,
            (Some(left), None) => left,
            _ => right,
        };
        let column = row.from + grapheme_start(stops, column);
        let column = match row.last {
            true => column,
            false => column.min(row.end.saturating_sub(1).max(row.start)),
        };

        TextPosition { line, column }
    }

    /// Символ под точкой для выбора слова: подсказка в коде и место за концом ряда - как у курсора.
    pub(super) fn char_for_word(&self, at: Point, place: Rect) -> TextPosition {
        let (row, x) = self.row_at_point(at, place);
        let past = row.laid.stops().last().is_none_or(|&end| x >= end);

        match past || self.inlay(&row, x).is_some() {
            true => self.caret_position_at(at, place),
            false => self.char_at(at, place),
        }
    }

    /// Символ, в ячейку которого попала точка; за концом строки - её последний символ.
    pub(super) fn char_at(&self, at: Point, place: Rect) -> TextPosition {
        let (row, x) = self.row_at_point(at, place);
        let stops = row.laid.stops();
        let right = stops.partition_point(|&stop| stop <= x);
        let column = right.saturating_sub(1).min(stops.len().saturating_sub(2));
        let last = self.editor.buffer().line_len(row.line).saturating_sub(1);

        TextPosition {
            line: row.line,
            column: (row.from + grapheme_start(stops, column)).min(last),
        }
    }
}
