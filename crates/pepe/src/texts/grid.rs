//! Раскладка видимых рядов: колонки слева от текста, видимая часть строки и связь точек с
//! символами.

use std::{ops::Range, sync::Arc};

use pepe_core::{Editor, Gap, Inlay, TextPosition, bidi::Direction};
use pepe_ui::draw::{
    DocBlock, Face, Fit, Fonts, Label, Line, TextDecorations, UiStyle,
    code::{
        NOTE_MIN, folded_span, gutter_width, icons_width, inlays_between, note_left, seek_line,
    },
    work_counts::{CountedLayout, count_layout},
};

use super::{
    paint::folded_label,
    view::{Grid, Row},
};
use crate::{
    exec::view::{Point, Rect},
    widget::{
        scroll::{max_top, page_rows},
        scrollbar,
    },
};

/// Границы видимой части длинной строки округляются до ячейки, кратной этому числу и ширине таба.
/// Поэтому табы считаются так же, как от начала строки, а при небольшой прокрутке вбок строка не
/// раскладывается заново.
const WINDOW_STEP: usize = 64;
/// Строка с письмом справа налево длиннее стольких символов раскладывается только в видимых
/// ячейках.
const MAX_WHOLE_LINE_LEN: usize = 4096;

impl Grid {
    fn new(editor: &Editor, left: f64, style: &UiStyle, fonts: &Fonts) -> Self {
        let cell = fonts.cell(style.scale);

        Grid {
            cell,
            gutter: gutter_width(editor, style.scale.ui, cell),
            shift: (left as f32 * cell).round(),
            line: style.line(),
        }
    }

    /// Сколько символов помещается правее номеров строк в области шириной `width`.
    pub(super) fn columns(&self, width: usize) -> f64 {
        f64::from((width as f32 - self.gutter) / self.cell).max(1.0)
    }

    /// Сколько ячеек по ширине и рядов по высоте видно в области `rect`.
    pub(super) fn page(&self, rect: Rect) -> (f64, f64) {
        (
            self.columns(rect.area().width),
            rect.height / self.line as f64,
        )
    }
}

/// Область текста, в которой раскладываются ряды.
pub(super) struct RowLayout<'a> {
    pub(super) editor: &'a Editor,
    /// Верх, нарисованный сейчас, в рядах.
    pub(super) top: f64,
    pub(super) grid: Grid,
    pub(super) style: &'a UiStyle,
    pub(super) fonts: &'a Fonts,
    pub(super) width: usize,
    /// Неподтверждённый текст IME: для него раздвинуто место перед главным курсором.
    pub(super) preedit: Option<Arc<Line>>,
}

impl<'a> RowLayout<'a> {
    pub(super) fn new(
        editor: &'a Editor,
        (left, top): (f64, f64),
        (style, fonts): (&'a UiStyle, &'a Fonts),
        width: usize,
        preedit: Option<&str>,
    ) -> Self {
        count_layout(CountedLayout::CodeRows);

        RowLayout {
            grid: Grid::new(editor, left, style, fonts),
            editor,
            top,
            style,
            fonts,
            width,
            preedit: preedit.map(|text| fonts.lay(Face::Code, text, style.scale)),
        }
    }

    /// Сколько рядов бывает вверху области высотой `height`: ниже прокрутка не идёт.
    pub(super) fn top_count(&self, height: usize) -> usize {
        max_top(self.editor.rows(), page_rows(height, self.grid.line)) + 1
    }

    /// Левый край колонок значков.
    pub(super) fn icons_left(&self) -> f32 {
        self.grid.gutter - icons_width(self.editor, self.style.scale.ui, self.grid.cell)
    }

    /// Место границы символа `column` ряда от левого края области.
    pub(super) fn char_edge(&self, row: &Row, column: usize) -> f32 {
        self.grid.gutter + row.continuation_indent - self.grid.shift + row.char_edge(column)
    }

    /// Места символов ряда от `from` до `to` от левого края области, слева направо.
    pub(super) fn char_ranges(&self, row: &Row, from: usize, to: usize) -> Vec<(f32, f32)> {
        let left = self.text_left(row);
        let index = |column: usize| column.saturating_sub(row.from);
        let ranges = row.laid_line.char_ranges(index(from), index(to));

        (ranges.into_iter())
            .map(|(start, end)| (left + start, left + end))
            .collect()
    }

    /// Левый край разложенной части ряда от левого края области.
    pub(super) fn text_left(&self, row: &Row) -> f32 {
        self.grid.gutter + row.continuation_indent - self.grid.shift + row.first_char_x
    }

    /// Правый край текста ряда от левого края области.
    pub(super) fn text_right(&self, row: &Row) -> f32 {
        self.text_left(row) + row.laid_line.width()
    }

    /// Кончается ли в ряду его строка.
    pub(super) fn is_line_end(&self, row: &Row) -> bool {
        row.last && self.editor.buffer().line_len(row.line) <= row.to
    }

    /// Докблок, который рисуется оформленным вместо строки `line`.
    pub(super) fn rendered_docblock<'d>(
        &self,
        decorations: &'d TextDecorations,
        line: usize,
    ) -> Option<&'d DocBlock> {
        let docs = &decorations.docs;
        let index = docs.binary_search_by_key(&line, |block| block.head).ok()?;

        self.editor.is_tall(line).then(|| &docs[index])
    }

    /// Подпись после конца ряда `row` и её левый край. Подпись укорочена до полосы прокрутки
    /// области шириной `width`; если помещается меньше `NOTE_MIN` символов, её нет.
    pub(super) fn note(
        &self,
        decorations: &TextDecorations,
        row: &Row,
        width: usize,
    ) -> Option<(Label, f32)> {
        let (_, text) = decorations
            .line_end_note
            .as_ref()
            .filter(|note| note.0 == row.line)?;
        if !self.is_line_end(row) || self.rendered_docblock(decorations, row.line).is_some() {
            return None;
        }
        let folded_label = folded_label(self.editor, decorations, row);
        let text_end = self.text_right(row);

        self.fitted_note(text, (text_end, row.top), folded_label.as_deref(), width)
    }

    /// Подпись удалённой строки `line`, ряд которой начинается на высоте `top`: её автор. Вместе с
    /// надписью и её левым краем возвращает и весь текст.
    pub(super) fn removed_note(
        &self,
        decorations: &TextDecorations,
        (line, top): (usize, i32),
        width: usize,
    ) -> Option<(String, Label, f32)> {
        let diff = decorations.inline_diff.as_ref()?;
        let text = diff.old_blame(line)?.note();
        let tab_width = self.editor.indentation().tab_width;
        let (_, laid_line) = diff.lay_old_line(line, tab_width, (self.fonts, self.style.scale));
        let text_end = self.grid.gutter - self.grid.shift + laid_line.width();
        let (label, left) = self.fitted_note(&text, (text_end, top), None, width)?;

        Some((text, label, left))
    }

    /// Раскладывает подпись `text` ряда с верхом `top`, текст которого кончается в `text_end`. Ряд,
    /// прокрученный вбок за свой конец, кончается у колонок слева: на них подпись не заходит.
    fn fitted_note(
        &self,
        text: &str,
        (text_end, top): (f32, i32),
        folded_label: Option<&str>,
        width: usize,
    ) -> Option<(Label, f32)> {
        let (style, grid) = (self.style, self.grid);
        let text_end = text_end.max(grid.gutter);
        let left = note_left(text_end, grid.cell, folded_label, style.scale.ui);
        let available_width = scrollbar::left_edge(width, style.scale) as f32 - left;
        if available_width < NOTE_MIN * grid.cell {
            return None;
        }
        let row = ((left, left + available_width), top, grid.line);
        let (face, scale) = (Face::Caption, style.scale);
        let frame = scale.row_frame(face, row);

        Some((
            self.fonts.label(face, text, frame, Fit::CutEnd, scale),
            left,
        ))
    }

    /// Промежутки между строками, видимые в области высотой `height`, и верх каждого.
    pub(super) fn visible_gaps(&self, height: usize) -> impl Iterator<Item = (Gap, i32)> {
        let rows = self.visible_rows(height);
        let last_row = rows.end.saturating_sub(1);
        let (first_line, last_line) = (
            self.editor.line_at(rows.start),
            self.editor.line_at(last_row),
        );
        // Свёрнутое под последней видимой строкой кончается дальше неё.
        let last_line = folded_span(self.editor, last_line).map_or(last_line, |(_, last)| last);
        let gaps = self.editor.gaps_between(first_line, last_line).iter();

        gaps.map(|gap| (*gap, self.row_top(self.editor.gap_row(gap.next_line))))
            .filter(move |(gap, top)| {
                *top < height as i32 && top + (gap.rows * self.grid.line) as i32 > 0
            })
    }

    /// Удалённая строка на высоте `y` области: номер в прежнем тексте и верх её ряда.
    pub(super) fn removed_line(
        &self,
        decorations: &TextDecorations,
        y: f64,
    ) -> Option<(usize, i32)> {
        let diff = decorations.inline_diff.as_ref()?;
        let y = y.floor() as i32;
        let height = usize::try_from(y + 1).ok()?;
        let line_height = self.grid.line as i32;

        self.visible_gaps(height).find_map(|(gap, top)| {
            let change = diff.removed_before(gap.next_line)?;
            let line = change.old.start + usize::try_from((y - top) / line_height).ok()?;
            let line_top = top + (y - top) / line_height * line_height;

            change.old.contains(&line).then_some((line, line_top))
        })
    }

    /// Ряды, видимые в области высотой `height`. Свёрнутые строки пропущены, а высокая строка даёт
    /// один ряд.
    pub(super) fn rows(&self, height: usize) -> Vec<Row> {
        let (first, hidden_height) = self.origin();
        let last = self.visible_rows(height).end;
        let mut rows: Vec<Row> = Vec::with_capacity(last.saturating_sub(first));
        // Направление ищется по всей строке, а рядов в перенесённой бывает много.
        let mut last_direction = None;
        for row in first..last {
            let (line, row_in_line) = self.locate_row(row);
            let is_same_row = |it: &Row| (it.line, it.row_in_line) == (line, row_in_line);
            if !rows.last().is_some_and(is_same_row) {
                let direction = match last_direction {
                    Some((last_line, direction)) if last_line == line => direction,
                    _ => self.editor.line_direction(line),
                };
                last_direction = Some((line, direction));
                rows.push(self.row((line, row_in_line), direction, (first, hidden_height)));
            }
        }

        rows
    }

    /// Номера рядов, видимых в области высотой `height`.
    fn visible_rows(&self, height: usize) -> Range<usize> {
        let (first, hidden_height) = self.origin();
        let last = first + (height + hidden_height).div_ceil(self.grid.line);

        first..last.min(self.editor.rows())
    }

    /// Первый видимый ряд и сколько точек его высоты ушло за верхний край.
    fn origin(&self) -> (usize, usize) {
        let offset = (self.top * self.grid.line as f64).round() as usize;

        (offset / self.grid.line, offset % self.grid.line)
    }

    /// Строка ряда `row` и номер ряда в ней.
    fn locate_row(&self, row: usize) -> (usize, usize) {
        let line = self.editor.line_at(row);
        // Пустые ряды над первой строкой относятся к ней.
        let row_in_line = row.saturating_sub(self.editor.row_of(line));

        (line, row_in_line.min(self.editor.breaks(line).len()))
    }

    /// Ряд номер `row_in_line` строки `line`, направление которой - `direction`.
    fn row(
        &self,
        (line, row_in_line): (usize, usize),
        direction: Option<Direction>,
        (first, hidden_height): (usize, usize),
    ) -> Row {
        let (editor, grid) = (self.editor, self.grid);
        let buffer = editor.buffer();
        let breaks = editor.breaks(line);
        let start = row_in_line.checked_sub(1).map_or(0, |index| breaks[index]);
        let end = breaks.get(row_in_line).copied();
        let end = end.unwrap_or_else(|| buffer.line_len(line));
        // Порядок показа зависит от всей строки, поэтому с письмом справа налево места есть у всех её
        // символов.
        let (from, from_cell, to) = match (editor.wrap_width() > 0, direction) {
            (true, _) => (start, 0, end),
            (false, Some(_)) => (0, 0, end),
            (false, None) => self.visible_part(line),
        };
        let tab_width = editor.indentation().tab_width;
        // Подсказки раздвигают готовую строку, и на места табов не влияют.
        let inlay_cells = |inlays: &[Inlay]| inlays.iter().map(Inlay::cells).sum::<usize>();
        let start_cell = match from_cell {
            0 => 0,
            _ => from_cell - inlay_cells(inlays_between(editor, line, 0, from)),
        };
        let is_wrapped = editor.wrap_width() > 0;
        let order = (direction.is_some() && (is_wrapped || to - from > MAX_WHOLE_LINE_LEN))
            .then(|| editor.line_order(line))
            .flatten();
        let laid_line = match order {
            // Ряд читается по всей строке: направление числа зависит и от букв прошлых рядов.
            Some(order) if is_wrapped => {
                let (row, all_cells) = (order.row(from..to), 0..u32::MAX as usize);

                (self.fonts).lay_visible(&row, all_cells, self.style.scale)
            }
            Some(order) => {
                let cells = self.visible_cells(line);

                (self.fonts).lay_visible(&order, cells, self.style.scale)
            }
            None => {
                let layout = (tab_width, start_cell, direction);
                let text = buffer.line(line, from..to);

                (self.fonts).lay_code(&text, layout, self.style.scale)
            }
        };
        let mut gaps: Vec<(usize, f32)> = (inlays_between(editor, line, from, to).iter())
            .map(|inlay| (inlay.at.column - from, inlay.cells() as f32 * grid.cell))
            .collect();
        let caret = editor.caret_position();
        let is_last = row_in_line == breaks.len();
        if let Some(preedit) = &self.preedit
            && caret.line == line
            && (start..end + usize::from(is_last)).contains(&caret.column)
            && caret.column >= from
        {
            gaps.push((caret.column - from, preedit.width()));
        }
        let laid_line = self.fonts.spread(&laid_line, &gaps);
        let top = (editor.row_of(line) + row_in_line) as i64 - first as i64;

        Row {
            line,
            row_in_line,
            start,
            end,
            last: is_last,
            top: (top * grid.line as i64 - hidden_height as i64) as i32,
            continuation_indent: match row_in_line {
                0 => 0.0,
                _ => editor.continuation_indent(line) as f32 * grid.cell,
            },
            from,
            to,
            first_char_x: from_cell as f32 * grid.cell,
            laid_line,
        }
    }

    /// Видимая часть строки `line` без переноса: первый символ, его ячейка и конец.
    fn visible_part(&self, line: usize) -> (usize, usize, usize) {
        let Grid { cell, shift, .. } = self.grid;
        let start_cell = (shift / cell) as usize;
        let end_cell = ((shift + self.width as f32) / cell).ceil() as usize;
        let step = WINDOW_STEP.next_multiple_of(self.editor.indentation().tab_width);
        let (from, cells_before) = seek_line(self.editor, line, start_cell / step * step);
        let length = end_cell.next_multiple_of(step) - cells_before.min(end_cell);

        (from, cells_before, from + length)
    }

    /// Ячейки строки `line` с письмом справа налево, которые могут быть видны. Подсказки и
    /// неподтверждённый текст IME раздвигают уже разложенное, поэтому слева взят запас на них, а с
    /// обеих сторон - ещё на слово: форма арабской буквы зависит от соседних.
    fn visible_cells(&self, line: usize) -> Range<usize> {
        let Grid { cell, shift, .. } = self.grid;
        let inlay_cells: usize = self.editor.inlays(line).iter().map(Inlay::cells).sum();
        let preedit_width = self.preedit.as_ref().map_or(0.0, |line| line.width());
        let gap_cells = inlay_cells + (preedit_width / cell).ceil() as usize;
        let start = ((shift / cell) as usize).saturating_sub(gap_cells + WINDOW_STEP);
        let end = ((shift + self.width as f32) / cell).ceil() as usize + WINDOW_STEP;

        start / WINDOW_STEP * WINDOW_STEP..end.next_multiple_of(WINDOW_STEP)
    }

    /// Ряд под точкой `at` области `rect` и место точки от начала его разложенной части.
    fn row_at_point(&self, at: Point, rect: Rect) -> (Row, f32) {
        let (first, hidden_height) = self.origin();
        let height = (at.y - rect.y).max(0.0) as usize + hidden_height;
        let row = (first + height / self.grid.line).min(self.editor.rows() - 1);
        let (line, row_in_line) = self.locate_row(row);
        let direction = self.editor.line_direction(line);
        let row = self.row((line, row_in_line), direction, (first, hidden_height));
        let Grid { gutter, shift, .. } = self.grid;
        let x = ((at.x - rect.x) as f32).max(gutter) - gutter - row.continuation_indent + shift
            - row.first_char_x;

        (row, x)
    }

    /// Ряд на высоте `y` от верха области; `None` - там текста уже нет.
    pub(super) fn row_at_height(&self, y: f64) -> Option<Row> {
        let (first, hidden_height) = self.origin();
        let row = first + (y.max(0.0) as usize + hidden_height) / self.grid.line;
        let (line, row_in_line) = (row < self.editor.rows()).then(|| self.locate_row(row))?;

        let direction = self.editor.line_direction(line);

        Some(self.row((line, row_in_line), direction, (first, hidden_height)))
    }

    /// Верх ряда экрана `row` от верха области.
    pub(super) fn row_top(&self, row: usize) -> i32 {
        let (first, hidden_height) = self.origin();

        ((row as i64 - first as i64) * self.grid.line as i64 - hidden_height as i64) as i32
    }

    /// Свёртка строк без изменений, чья подпись стоит на высоте `y` области.
    pub(super) fn unchanged_fold(
        &self,
        decorations: &TextDecorations,
        y: f64,
    ) -> Option<(usize, usize)> {
        let diff = decorations.inline_diff.as_ref()?;
        let folds = diff.folds.iter().copied();

        folds.into_iter().find(|(_, last)| {
            let top = f64::from(self.row_top(self.editor.gap_row(last + 1)));

            (top..top + self.grid.line as f64).contains(&y)
        })
    }

    /// Символ, перед которым стоит подсказка в коде, если на ней место `x` ряда `row`.
    fn inlay(&self, row: &Row, x: f32) -> Option<usize> {
        let inlays = inlays_between(self.editor, row.line, row.from, row.to);

        inlays.iter().find_map(|inlay| {
            let (left, width) = self.inlay_place(row, inlay);

            (left..left + width).contains(&x).then_some(inlay.at.column)
        })
    }

    /// Левый край места подсказки `inlay` от начала разложенной части ряда и его ширина.
    pub(super) fn inlay_place(&self, row: &Row, inlay: &Inlay) -> (f32, f32) {
        let (column, width) = (
            inlay.at.column - row.from,
            inlay.cells() as f32 * self.grid.cell,
        );
        // Неподтверждённый текст IME стоит у самого курсора, между ним и подсказкой.
        let preedit = (self.preedit.as_ref())
            .filter(|_| self.editor.caret_position() == inlay.at)
            .map_or(0.0, |line| line.width());
        let left = row.laid_line.gap_left(column, width + preedit);

        match row.laid_line.is_right_to_left_at(column) {
            true => (left + preedit, width),
            false => (left, width),
        }
    }

    /// Ближайшая к точке граница между символами. На подсказке в коде это граница после неё. Если
    /// за рядом идёт продолжение строки, граница в его конце уже принадлежит следующему ряду.
    pub(super) fn caret_position_at(&self, at: Point, rect: Rect) -> TextPosition {
        let (row, x) = self.row_at_point(at, rect);
        let line = row.line;
        if let Some(column) = self.inlay(&row, x) {
            return TextPosition { line, column };
        }
        let column = row.from + row.laid_line.caret_at(x);
        let column = match row.last {
            true => column,
            false => column.min(row.end.saturating_sub(1).max(row.start)),
        };

        TextPosition { line, column }
    }

    /// Символ под точкой, с которого выбирают слово. На подсказке в коде и за концом ряда это
    /// граница, как у курсора.
    pub(super) fn char_for_word(&self, at: Point, rect: Rect) -> TextPosition {
        let (row, x) = self.row_at_point(at, rect);
        let is_past_end = x >= row.laid_line.width();

        match is_past_end || self.inlay(&row, x).is_some() {
            true => self.caret_position_at(at, rect),
            false => self.char_at(at, rect),
        }
    }

    /// Символ, в ячейку которого попала точка; за концом строки это её последний символ.
    pub(super) fn char_at(&self, at: Point, rect: Rect) -> TextPosition {
        let (row, x) = self.row_at_point(at, rect);
        let last_column = self.editor.buffer().line_len(row.line).saturating_sub(1);

        TextPosition {
            line: row.line,
            column: (row.from + row.laid_line.char_at(x)).min(last_column),
        }
    }
}
