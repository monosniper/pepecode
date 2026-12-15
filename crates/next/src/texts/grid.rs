//! Раскладка видимых рядов: колонки слева, окно строки, место символа и символ под точкой.

use std::sync::Arc;

use pepe_core::{Cursor, Editor};
use pepe_ui::draw::{
    Face, Fonts, Look,
    code::{digits, gutter_width, seek_line, sign_start, within},
};

use super::view::{Grid, Row};
use crate::exec::view::{Point, Rect};

/// Окно непереносимой строки кончается и начинается на ячейке, кратной этому: табы считаются так
/// же, как от начала строки, а сдвиг вбок в пределах шага не раскладывает строку заново.
const STEP: usize = 64;

impl Grid {
    pub(super) fn new(editor: &Editor, look: &Look, fonts: &Fonts) -> Self {
        let cell = fonts.cell(look.scale);

        Grid {
            cell,
            gutter: gutter_width(digits(editor), look.scale.ui, cell),
            shift: (editor.left() as f32 * cell).round(),
            line: look.line(),
        }
    }

    /// Сколько символов помещается правее номеров строк в области шириной `width`.
    pub(super) fn columns(&self, width: f64) -> usize {
        ((width as f32 - self.gutter) / self.cell).max(1.0) as usize
    }
}

/// Область текста, в которой раскладываются ряды.
pub(super) struct Sheet<'a> {
    pub(super) editor: &'a Editor,
    pub(super) grid: Grid,
    pub(super) look: &'a Look,
    pub(super) fonts: &'a Fonts,
    pub(super) width: usize,
}

impl<'a> Sheet<'a> {
    pub(super) fn new(
        editor: &'a Editor,
        (look, fonts): (&'a Look, &'a Fonts),
        width: usize,
    ) -> Self {
        Sheet {
            grid: Grid::new(editor, look, fonts),
            editor,
            look,
            fonts,
            width,
        }
    }

    /// Ряды области высотой `height` с рядом `top` вверху: свёрнутые строки пропущены, высокая
    /// строка - один ряд.
    pub(super) fn rows(&self, top: f64, height: usize) -> Vec<Row> {
        let (first, hidden) = self.origin(top);
        let last = first + (height + hidden).div_ceil(self.grid.line);
        let last = last.min(self.editor.rows());
        let mut rows: Vec<Row> = Vec::with_capacity(last.saturating_sub(first));
        for row in first..last {
            let (line, piece) = self.piece(row);
            let known = |it: &Row| (it.line, it.piece) == (line, piece);
            if !rows.last().is_some_and(known) {
                rows.push(self.row(line, piece, (first, hidden)));
            }
        }

        rows
    }

    /// Первый видимый ряд и его часть в точках, ушедшая за верхний край.
    fn origin(&self, top: f64) -> (usize, usize) {
        let offset = (top * self.grid.line as f64).round() as usize;

        (offset / self.grid.line, offset % self.grid.line)
    }

    /// Строка ряда `row` и номер ряда в ней.
    fn piece(&self, row: usize) -> (usize, usize) {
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
        let laid = self.fonts.lay(Face::Code, &text, self.look.scale);
        let laid = match within(editor, line, from, to) {
            [] => laid,
            inlays => Arc::new(laid.spread(from, inlays, grid.cell)),
        };
        let top = (editor.row_of(line) + piece) as i64 - first as i64;

        Row {
            line,
            piece,
            start,
            end,
            last: piece == breaks.len(),
            top: (top * grid.line as i64 - hidden as i64) as i32,
            lead: match piece {
                0 => 0.0,
                _ => editor.continuation_indent(line) as f32 * grid.cell,
            },
            from,
            to,
            before: from_cell as f32 * grid.cell,
            laid,
        }
    }

    /// Видимое окно строки `line` без переноса: первый символ, его ячейка и конец.
    fn window(&self, line: usize) -> (usize, usize, usize) {
        let Grid { cell, shift, .. } = self.grid;
        let start = (shift / cell) as usize;
        let end = ((shift + self.width as f32) / cell).ceil() as usize;
        let (from, before) = seek_line(self.editor, line, start / STEP * STEP);
        let limit = end.next_multiple_of(STEP) - before.min(end);

        (from, before, from + limit)
    }

    /// Ряд под точкой `at` области `place` и место точки от начала его окна.
    fn under(&self, at: Point, place: Rect, top: f64) -> (Row, f32) {
        let (first, hidden) = self.origin(top);
        let down = (at.y - place.y).max(0.0) as usize + hidden;
        let row = (first + down / self.grid.line).min(self.editor.rows() - 1);
        let (line, piece) = self.piece(row);
        let row = self.row(line, piece, (first, hidden));
        let Grid { gutter, shift, .. } = self.grid;
        let x = ((at.x - place.x) as f32).max(gutter) - gutter - row.lead + shift - row.before;

        (row, x)
    }

    /// Подсказка окна `row` под местом `x`: символ, перед которым она стоит.
    fn inlay(&self, row: &Row, x: f32) -> Option<usize> {
        let inlays = within(self.editor, row.line, row.from, row.to);

        inlays.iter().find_map(|inlay| {
            let right = *row.laid.stops().get(inlay.at.column - row.from)?;
            let left = right - inlay.cells() as f32 * self.grid.cell;

            (left..right).contains(&x).then_some(inlay.at.column)
        })
    }

    /// Ближайшая к точке граница между символами. Щелчок по подсказке - символ после неё; конец
    /// ряда, за которым идёт продолжение строки, - уже начало следующего ряда.
    pub(super) fn boundary(&self, at: Point, place: Rect, top: f64) -> Cursor {
        let (row, x) = self.under(at, place, top);
        let line = row.line;
        if let Some(column) = self.inlay(&row, x) {
            return Cursor { line, column };
        }
        let stops = row.laid.stops();
        let right = stops.partition_point(|&stop| stop < x);
        let column = match (right.checked_sub(1), stops.get(right)) {
            (Some(left), Some(stop)) if x - stops[left] < stop - x => left,
            (Some(left), None) => left,
            _ => right,
        };
        let column = row.from + sign_start(stops, column);
        let column = match row.last {
            true => column,
            false => column.min(row.end.saturating_sub(1).max(row.start)),
        };

        Cursor { line, column }
    }

    /// Символ, в ячейку которого попала точка; за концом строки - её последний символ.
    pub(super) fn sign(&self, at: Point, place: Rect, top: f64) -> Cursor {
        let (row, x) = self.under(at, place, top);
        let stops = row.laid.stops();
        let right = stops.partition_point(|&stop| stop <= x);
        let column = right.saturating_sub(1).min(stops.len().saturating_sub(2));
        let last = self.editor.buffer().line_len(row.line).saturating_sub(1);

        Cursor {
            line: row.line,
            column: (row.from + sign_start(stops, column)).min(last),
        }
    }
}
