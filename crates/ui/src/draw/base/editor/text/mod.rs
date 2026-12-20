//! Текст редактора: видимые строки и геометрия попадания указателя в текст и в знаки;
//! раскладка строки с фоном и подчёркиваниями - `row`, колонка номеров с её знаками - `gutter`,
//! подсказки в коде - `inlay`.

use crate::draw::base::{kit, *};

mod grid;
pub(crate) mod gutter;
pub(crate) mod inlay;
pub(crate) mod row;

pub use grid::Sheet;
pub(in crate::draw::base) use grid::{Grid, Laid};
pub use gutter::MethodSign;
pub(crate) use gutter::{FOLD, GIT, MARK, TEXT_PAD, digits, gutter_width, margin};
use inlay::draw_inlays;
pub(crate) use pepe_core::cells::seek;
pub(crate) use row::{backgrounds, fold_badge_span, folded_more, lay_piece, lay_row, underlines};
use row::{note_left, paint_tokens};

/// Разложенное окно строки файла.
pub(crate) struct Row {
    pub(crate) number: LaidOutLines,
    pub(crate) text: LaidOutLines,
    /// Символы строки, разложенные в `text`: с номера `from`, запрошено `limit` штук.
    pub(crate) source: String,
    pub(crate) from: usize,
    pub(crate) limit: usize,
    /// Ячейка, с которой начинается символ `from`, и сколько ячеек занимает окно с подсказками.
    pub(crate) from_cell: usize,
    pub(crate) cells: usize,
    /// Номер текста (`Buffer::revision`), при котором окно разложено.
    pub(crate) revision: u64,
    /// Участки цветов окна с токенами сервера поверх.
    pub(crate) painted: Option<MergedColors>,
    /// Подсказки перед символами окна: под них оно раздвинуто.
    pub(crate) inlays: Vec<pepe_core::Inlay>,
}

/// Участки цветов окна строки с токенами сервера поверх и то, из чего они сложены: номер текста,
/// участки грамматики строки и токены файла. Ссылки держат прежние участки и токены живыми:
/// новые не займут их адрес, и сравнение по адресу не ошибётся.
pub(crate) struct MergedColors {
    revision: u64,
    tints: Arc<[crate::syntax::Span]>,
    tokens: Arc<[crate::semantic::Token]>,
    spans: Vec<crate::syntax::Span>,
}

impl Row {
    /// Показывает ли окно ячейки от `start` до `end` строки `index` в её нынешнем виде.
    pub(crate) fn shows(&self, editor: &Editor, index: usize, start: usize, end: usize) -> bool {
        let (buffer, window) = (editor.buffer(), self.from..self.from + self.limit);
        let reaches = buffer.line_len(index) <= window.end || self.from_cell + self.cells >= end;
        // Окно не с начала строки зависит от всего текста левее него: от него отсчитаны и номер
        // первого символа, и его ячейка. Такое окно годится только для того же текста.
        let anchored = self.from == 0 || self.revision == buffer.revision();

        let inlays = inlay::within(editor, index, window.start, window.end);

        self.from_cell <= start
            && reaches
            && anchored
            && self.inlays == inlays
            && buffer.line_is(index, window, &self.source)
    }

    /// Положение символа `column` в пикселях от начала строки файла; для символа вне окна -
    /// ближайший край окна.
    pub(crate) fn stop(&self, column: usize, cell: f32) -> f32 {
        let within = column
            .saturating_sub(self.from)
            .min(self.text.stops.len() - 1);

        self.from_cell as f32 * cell + self.text.stops[within]
    }
}

/// Ячейка строки, в которой стоит курсор.
pub fn cursor_column(editor: &Editor) -> f64 {
    let cursor = editor.cursor();

    (editor.cell_column(cursor) + inlay::cells_before(editor, cursor)) as f64
}

/// Позиция области просмотра в целых пикселях:
/// первая видимая строка и её часть, ушедшая за верхний край.
pub(crate) fn origin(editor: &Editor, scale: f32) -> (usize, usize) {
    rows_from(editor.top(), line_height(scale))
}

/// Первая видимая строка списка с дробным верхом `top` (в строках высотой `line` пикселей) и
/// её часть в пикселях, ушедшая за верхний край.
pub fn rows_from(top: f64, line: usize) -> (usize, usize) {
    let offset = (top * line as f64).round() as usize;

    (offset / line, offset % line)
}

/// Ряд строки файла на экране: номер строки, верх, разложенное окно, ширина колонки номеров,
/// сдвиг текста влево, ширина символа и высота строки. У перенесённой строки ряд - её часть:
/// `lead` - отступ продолжения в пикселях, `first` и `last` - первый ли это ряд строки
/// и последний ли.
pub(crate) struct VisibleRow<'a> {
    pub(crate) index: usize,
    pub(crate) top: i32,
    pub(crate) row: &'a Row,
    pub(crate) gutter: f32,
    pub(crate) shift: f32,
    pub(crate) cell: f32,
    pub(crate) height: usize,
    pub(crate) lead: f32,
    pub(crate) first: bool,
    pub(crate) last: bool,
}

impl VisibleRow<'_> {
    /// Граница символа `column` от левого края кадра.
    pub(crate) fn stop(&self, column: usize) -> f32 {
        self.gutter + self.lead - self.shift + self.row.stop(column, self.cell)
    }

    /// Задевает ли ряд место строки от символа `from` до `to`: у ряда, за которым идёт
    /// продолжение строки, его конец - уже следующий ряд.
    pub(crate) fn meets(&self, from: usize, to: usize) -> bool {
        let (start, end) = (self.row.from, self.row.from + self.row.limit);

        self.first && self.last || (to > start && (from < end || self.last))
    }
}

impl Painter {
    pub(crate) fn text(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        editor: &Editor,
        decor: &TextDecorations,
        caret: bool,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let cell = self.cell_width(scale);
        let buffer = editor.buffer();
        let digits = digits(editor);
        let lit = match self.hover {
            Target::Sign(line) | Target::Contract(line, _) | Target::Fold(line, _) => Some(line),
            _ => None,
        };
        let self_hover = self.hover;
        let whole = Rect {
            left: 0.0,
            top: 0,
            width: width as f32,
            height,
        };
        self.hit(canvas, whole, Target::Text, kit::Role::Text);
        // Знаки у номеров строк и плашки свёрнутого: места в карте после строк.
        let mut spots = Vec::new();
        // Левый край и верх подписи строки: рисуется после строк.
        let mut note_at = None;
        let Self {
            fonts,
            glyphs,
            rows,
            rows_for,
            labels,
            icons,
            ..
        } = self;
        let laid_for = (width, scale, digits, cell);
        if *rows_for != laid_for {
            rows.clear();
            *rows_for = laid_for;
        }
        let line_height = line_height(scale);
        let (first, hidden) = origin(editor, scale);
        let count = (height + hidden)
            .div_ceil(line_height)
            .min(editor.rows() - first);
        let wrap = editor.wrap_width() > 0;
        // Ряды экрана: строка файла и номер её ряда; свёрнутые строки пропущены, высокая
        // строка - одна.
        let mut pieces: Vec<(usize, usize)> = Vec::with_capacity(count);
        for row in first..first + count {
            let line = editor.line_at(row);
            let piece = (row - editor.row_of(line)).min(editor.breaks(line).len());
            if pieces.last() != Some(&(line, piece)) {
                pieces.push((line, piece));
            }
        }
        let mut shown = Vec::with_capacity(pieces.len());
        let mut drawn = Vec::with_capacity(pieces.len());
        // Курсоры и выделения, задевающие видимые строки.
        let seen =
            pieces.first().map_or(0, |piece| piece.0)..=pieces.last().map_or(0, |piece| piece.0);
        let (mut carets, mut selected) = (Vec::new(), Vec::new());
        for (cursor, anchor) in editor.carets() {
            let (start, end) = (cursor.min(anchor), cursor.max(anchor));
            if seen.contains(&cursor.line) {
                carets.push(cursor);
            }
            if start != end && start.line <= *seen.end() && end.line >= *seen.start() {
                selected.push((start, end));
            }
        }
        let gutter = gutter_width(digits, scale, cell);
        // Сдвиг текста влево в целых пикселях и видимые ячейки строки: от `start` до `end`.
        let shift = (editor.left() as f32 * cell).round();
        let cells = (
            (shift / cell) as usize,
            ((shift + width as f32) / cell).ceil() as usize,
        );
        let keys: Vec<(usize, usize)> = (pieces.iter())
            .map(|&(index, piece)| (index, start_of(editor, index, piece)))
            .collect();
        rows.retain(|key, _| keys.contains(key));
        for (&(index, piece), &key) in pieces.iter().zip(&keys) {
            let breaks = editor.breaks(index);
            match wrap {
                true => {
                    let end = breaks.get(piece).copied().unwrap_or(buffer.line_len(index));
                    lay_piece(rows, fonts, editor, (index, key.1, end), (scale, cell));
                }
                false => lay_row(rows, fonts, editor, index, cells, (scale, cell)),
            }
            let tinted = (decor.tints.as_ref()).and_then(|tints| tints.get(index));
            if let (Some(tints), Some(tokens)) = (tinted, &decor.tokens) {
                paint_tokens(rows.get_mut(&key), buffer, index, tints, tokens);
            }
            let row = &rows[&key];
            let top = (editor.row_of(index) + piece) as i64 - first as i64;
            let lead = match piece {
                0 => 0.0,
                _ => editor.continuation_indent(index) as f32 * cell,
            };
            let at = VisibleRow {
                index,
                top: (top * line_height as i64 - hidden as i64) as i32,
                row,
                gutter,
                shift,
                cell,
                height: line_height,
                lead,
                first: piece == 0,
                last: piece == breaks.len(),
            };
            drawn.push(Laid {
                top: at.top,
                line: index,
                start: key.1,
                lead,
                last: at.last,
            });
            let plate_lit = matches!(self_hover, Target::Plate(head, _) if head == index);
            let line = |left: f32, right: f32| Rect {
                left,
                top: at.top,
                width: right - left,
                height: line_height,
            };
            let folded = folded_span(editor, index);
            let foldable = (decor.foldable)
                .binary_search_by_key(&index, |fold| fold.0)
                .ok()
                .map(|at| decor.foldable[at]);
            if let Some((head, last)) = folded.or(foldable).filter(|_| at.first) {
                let right = gutter - TEXT_PAD * scale;
                spots.push((line(right - FOLD * scale, right), Target::Fold(head, last)));
            }
            let contract = (decor.contracts)
                .binary_search_by_key(&index, |mark| mark.line)
                .ok()
                .map(|at| Target::Contract(index, decor.contracts[at].column));
            let sign = (decor.method_sign(index).map(|_| Target::Sign(index))).or(contract);
            if let Some(sign) = sign.filter(|_| at.first) {
                let left = gutter - (MARK + GIT + FOLD + TEXT_PAD) * scale;
                spots.push((line(left, left + MARK * scale), sign));
            }
            if at.first {
                shown.push((index, at.top));
            }
            // Оформленный докблок рисуется поверх своих рядов после строк.
            let doc = editor.is_tall(index)
                && (decor.docs)
                    .binary_search_by_key(&index, |block| block.head)
                    .is_ok();
            if doc {
                let painter = (&mut *fonts, &mut *glyphs);
                let theme = (&theme, &mut *icons, lit == Some(index));
                margin(canvas, painter, &at, (editor, decor), theme, scale);
                continue;
            }
            if let Some(more) = folded_more(editor, index).filter(|_| at.last) {
                let (left, right) = fold_badge_span(&at, &more, scale);
                let (head, last) = folded.unwrap_or((index, index));
                spots.push((line(left, right), Target::Plate(head, last)));
            }
            let under = (editor, decor, &selected[..]);
            backgrounds(canvas, &at, under, (&theme, plate_lit), scale);
            let origin = at.gutter + at.lead - shift + row.from_cell as f32 * cell;
            // Участки цветов считаются в байтах от начала строки, глифы - от начала окна.
            let spans = match (&row.painted, tinted) {
                (Some(painted), Some(_)) if decor.tokens.is_some() => Some(&painted.spans[..]),
                (_, spans) => spans.map(|spans| &spans[..]),
            };
            let tint = spans.map(|spans| {
                let base = match row.from {
                    0 => 0,
                    from => buffer.line_byte(index, from),
                };

                (spans, base, &theme)
            });
            let text_at = (origin, at.top);
            draw_tinted(canvas, fonts, glyphs, &row.text, text_at, theme.text, tint);
            underlines(canvas, &at, &decor.problems, &theme, scale);
            draw_inlays(canvas, (fonts, glyphs, labels), &at, &theme, scale);
            let ends = buffer.line_len(index) <= row.from + row.limit && at.last;
            if let Some(more) = folded_more(editor, index).filter(|_| ends) {
                let left = at.stop(usize::MAX) + cell;
                let laid = kit::label(labels, fonts, Face::Code, more, scale);
                draw(canvas, fonts, glyphs, laid, left, at.top, theme.dim);
            }
            // Подпись строки стоит после её конца, если конец строки попал в разложенное окно.
            if decor.note.as_ref().is_some_and(|(line, _)| *line == index) && ends {
                let folded = folded_more(editor, index);
                let left = note_left(at.stop(usize::MAX), cell, folded.as_deref(), scale);
                note_at = Some((left, at.top));
            }
            // У ряда, за которым идёт продолжение, курсор в его конце стоит уже в следующем.
            let laid = row.from..row.from + row.text.stops.len() - usize::from(!at.last);
            let here = carets.iter().filter(|cursor| cursor.line == index);
            for cursor in here.filter(|cursor| caret && laid.contains(&cursor.column)) {
                let left = at.stop(cursor.column);
                let thick = (CURSOR_WIDTH * scale).round().max(1.0);
                canvas.fill(left, left + thick, at.top, line_height, theme.cursor);
            }
            let painter = (&mut *fonts, &mut *glyphs);
            let theme = (&theme, &mut *icons, lit == Some(index));
            margin(canvas, painter, &at, (editor, decor), theme, scale);
        }
        self.grid.laid(canvas.area, (gutter, shift, cell), drawn);
        let docs = Arc::clone(&decor.docs);
        self.docs(canvas, scale, (editor, &docs), &shown, (gutter, shift));
        for (rect, target) in spots {
            let method = match target {
                Target::Sign(line) => decor.method_sign(line),
                _ => None,
            };
            match method {
                Some(method) => {
                    let tip = kit::Tip::Text(std::sync::Arc::clone(&method.tip));
                    self.hit_tip(canvas, rect, target, kit::Role::Button, tip);
                }
                None => self.hit(canvas, rect, target, kit::Role::Button),
            }
        }
        if let (Some(at), Some((line, text))) = (note_at, &decor.note) {
            let right = bar_left(width, scale) as f32;
            self.row_note(canvas, scale, (at, right), (*line, text));
        }
    }

    /// Ближайшая к точке кадра высотой `height` граница между символами.
    /// `None` - точка вне области текста или её строка не нарисована.
    pub fn locate(
        &self,
        x: f64,
        y: f64,
        height: usize,
        scale: f32,
        editor: &Editor,
    ) -> Option<Cursor> {
        let (line, x, row, last) = self.row(x, y, height, scale, editor)?;
        let column = column_at(row, x, last, self.rows_for.3);

        Some(Cursor { line, column })
    }

    /// Символ, в ячейку которого попала точка; за концом строки - её последний символ.
    pub fn cell(
        &self,
        x: f64,
        y: f64,
        height: usize,
        scale: f32,
        editor: &Editor,
    ) -> Option<Cursor> {
        let (line, x, row, _) = self.row(x, y, height, scale, editor)?;
        let stops = &row.text.stops;
        let right = stops.partition_point(|&stop| stop <= x);
        let column = right.saturating_sub(1).min(stops.len().saturating_sub(2));
        let column = sign_start(stops, column);
        let last = editor.buffer().line_len(line).saturating_sub(1);

        Some(Cursor {
            line,
            column: (row.from + column).min(last),
        })
    }

    /// Строка файла под точкой, положение точки от начала разложенного окна её ряда, само окно
    /// и последний ли это ряд строки.
    pub(crate) fn row(
        &self,
        x: f64,
        y: f64,
        height: usize,
        scale: f32,
        editor: &Editor,
    ) -> Option<(usize, f32, &Row, bool)> {
        if y < 0.0 || y as usize >= height {
            return None;
        }
        let (first, hidden) = origin(editor, scale);
        let row = (first + (y as usize + hidden) / line_height(scale)).min(editor.rows() - 1);
        let line = editor.line_at(row);
        let breaks = editor.breaks(line).len();
        let piece = (row - editor.row_of(line)).min(breaks);
        let laid = self.rows.get(&(line, start_of(editor, line, piece)))?;
        let cell = self.rows_for.3;
        let shift = (editor.left() as f32 * cell).round();
        let lead = match piece {
            0 => 0.0,
            _ => editor.continuation_indent(line) as f32 * cell,
        };
        // Точка на номерах строк считается стоящей на их правом краю: левее него окно из кэша
        // и свежее окно могут начинаться с разных символов.
        let gutter = self.laid_gutter();
        let x = (x as f32).max(gutter) - gutter - lead + shift - laid.from_cell as f32 * cell;

        Some((line, x, laid, piece == breaks))
    }
}

/// Ближайшая к точке `x` окна ряда `row` граница между символами, номер символа в строке;
/// `last` - ряд последний у строки, `cell` - ширина символа.
fn column_at(row: &Row, x: f32, last: bool, cell: f32) -> usize {
    // Щелчок по подсказке - к символу после неё.
    if let Some(column) = inlay::under(row, x, cell) {
        return column;
    }
    let stops = &row.text.stops;
    let right = stops.partition_point(|&stop| stop < x);
    let column = match (right.checked_sub(1), stops.get(right)) {
        (Some(left), Some(stop)) if x - stops[left] < stop - x => left,
        (Some(left), None) => left,
        _ => right,
    };
    let column = sign_start(stops, column);
    // Конец ряда, за которым идёт продолжение строки, - уже начало следующего ряда.
    let column = match last {
        true => column,
        false => column.min(row.limit.saturating_sub(1)),
    };

    row.from + column
}

/// Свёрнутое с первой строкой `line`: первая и последняя строки.
pub fn folded_span(editor: &Editor, line: usize) -> Option<(usize, usize)> {
    let folds = editor.folds();
    let at = folds.binary_search_by_key(&line, |fold| fold.head).ok()?;

    Some((folds[at].head, folds[at].last))
}

/// Первый символ графемы, в которой стоит символ `column`: у символов внутри графемы граница
/// та же, что у её первого.
pub fn sign_start(stops: &[f32], column: usize) -> usize {
    let at = stops.get(column).copied().unwrap_or(f32::INFINITY);

    stops[..column.min(stops.len())].partition_point(|&stop| stop < at)
}

/// Первый символ ряда `piece` строки `index`: ключ его окна среди разложенных.
fn start_of(editor: &Editor, index: usize, piece: usize) -> usize {
    piece
        .checked_sub(1)
        .map_or(0, |piece| editor.breaks(index)[piece])
}

#[cfg(test)]
mod wide_tests;

#[cfg(test)]
pub(crate) mod tests {
    use pepe_core::{Command, Motion};

    use super::*;
    use crate::draw::base::tests::{editor, whole};

    const BACKGROUND: u32 = Theme::DARK.background;
    const CURSOR: u32 = Theme::DARK.cursor;
    const TEXT: u32 = Theme::DARK.text;
    const DIM: u32 = Theme::DARK.dim;
    /// Колонка номеров строк в файле до 99 строк.
    const NUMBERS: usize = 44;

    pub(crate) const WIDTH: usize = 400;
    pub(crate) const ROW: usize = LINE_HEIGHT as usize;

    /// Высота кадра в `rows` строк текста.
    pub(crate) fn tall(rows: usize) -> usize {
        ROW * rows
    }

    /// Кадр области редактора шириной `width` в `rows` строк при масштабе `scale`: редактор
    /// `editor` с оформлением `decor`, курсор виден при `caret`.
    fn render(
        painter: &mut Painter,
        (editor, decor): (&Editor, &TextDecorations),
        (width, rows, scale): (usize, usize, f32),
        caret: bool,
    ) -> Vec<u32> {
        let mut pixels = vec![0; width * tall(rows)];
        painter.pane(
            &mut whole(&mut pixels, width),
            scale,
            (Some(editor), decor, None, None),
            caret,
        );

        pixels
    }

    fn frame(name: &str, content: &str, rows: usize) -> Vec<u32> {
        paint(&editor(name, content), rows)
    }

    pub(crate) fn paint(editor: &Editor, rows: usize) -> Vec<u32> {
        render(
            &mut Painter::new(),
            (editor, &TextDecorations::default()),
            (WIDTH, rows, 1.0),
            true,
        )
    }

    /// Пиксели строки `row` в колонках `columns`.
    fn area(pixels: &[u32], row: usize, columns: std::ops::Range<usize>) -> Vec<u32> {
        (row * ROW..(row + 1) * ROW)
            .flat_map(|y| pixels[y * WIDTH..][columns.clone()].iter().copied())
            .collect()
    }

    #[test]
    fn numbers_are_dim_and_text_is_bright() {
        let mut editor = editor("colors", "привет\n");
        // Курсор на второй строке: номер первой - обычного цвета.
        editor.apply(Command::Place {
            cursor: Cursor { line: 1, column: 0 },
            select: false,
        });
        let pixels = paint(&editor, 4);
        let (number, text) = (
            area(&pixels, 0, 0..NUMBERS),
            area(&pixels, 0, NUMBERS..WIDTH),
        );

        assert!(number.contains(&DIM) && !number.contains(&TEXT));
        assert!(text.contains(&TEXT) && !text.contains(&DIM));
        // Строка курсора - на своём фоне, номер - цветом `accent`, слева черта.
        let current = area(&pixels, 1, 0..NUMBERS);
        assert!(current.contains(&Theme::DARK.accent) && current.contains(&Theme::DARK.current));
        assert!(
            area(&pixels, 2, 0..WIDTH)
                .iter()
                .all(|&pixel| pixel == BACKGROUND)
        );
    }

    #[test]
    fn tab_stops_do_not_depend_on_line_number_width() {
        let pixels = frame("tabs", &format!("{}\tx\n    x", "\n".repeat(9)), 13);

        assert!(
            area(&pixels, 9, 44..WIDTH)
                .iter()
                .any(|&pixel| pixel != BACKGROUND)
        );
        assert_eq!(area(&pixels, 9, 44..WIDTH), area(&pixels, 10, 44..WIDTH));
    }

    #[test]
    fn paragraph_separators_of_mixed_direction_do_not_panic() {
        frame("bidi", "x\u{2029}שלום\n\u{1c}ש\u{85}x", 4);
    }

    #[test]
    fn scrolled_frame_starts_from_the_top_line() {
        let mut editor = editor("scrolled", "x\n\ny");
        editor.apply(Command::Scroll(1.0));
        let pixels = paint(&editor, 4);

        assert!(area(&pixels, 0, 0..NUMBERS).contains(&DIM));
        assert!(
            area(&pixels, 0, NUMBERS..WIDTH)
                .iter()
                .all(|&pixel| pixel == BACKGROUND)
        );
        assert!(
            area(&pixels, 1, NUMBERS..WIDTH)
                .iter()
                .any(|&pixel| pixel != BACKGROUND)
        );
        assert!(
            area(&pixels, 2, 0..WIDTH)
                .iter()
                .all(|&pixel| pixel == BACKGROUND)
        );
    }

    #[test]
    fn reused_painter_draws_the_same_as_a_fresh_one() {
        let content: String = (0..200)
            .map(|index| format!("{index} {}\n", "длинная строка ".repeat(40)))
            .collect();
        let mut editor = editor("reuse", &content);
        let mut painter = Painter::new();
        // Сдвиг, возврат на строку, прыжок, затем на месте: кадр шире и другой масштаб.
        for (scroll, width, scale) in [
            (0.0, 250, 1.0),
            (1.3, 250, 1.0),
            (-1.0, 250, 1.0),
            (150.0, 250, 1.0),
            (0.0, WIDTH, 1.0),
            (0.0, WIDTH, 1.5),
        ] {
            editor.apply(Command::Scroll(scroll));
            let frame = |painter: &mut Painter| {
                render(
                    painter,
                    (&editor, &TextDecorations::default()),
                    (width, 6, scale),
                    true,
                )
            };

            assert_eq!(
                frame(&mut painter),
                frame(&mut Painter::new()),
                "прокрутка {scroll}, ширина {width}, масштаб {scale}"
            );
        }
    }

    #[test]
    fn hidden_caret_leaves_the_rest_of_the_frame_intact() {
        let editor = editor("blink", "привет");
        let mut painter = Painter::new();
        let mut frame = |caret| {
            render(
                &mut painter,
                (&editor, &TextDecorations::default()),
                (WIDTH, 4, 1.0),
                caret,
            )
        };
        let (shown, hidden) = (frame(true), frame(false));
        // Левее текста цвета курсора - черта и номер строки курсора.
        let text =
            |pixels: &[u32]| (pixels.chunks(WIDTH)).any(|row| row[NUMBERS..].contains(&CURSOR));

        assert!(text(&shown) && !text(&hidden));
        assert!(
            shown
                .iter()
                .zip(&hidden)
                .all(|(shown, hidden)| shown == hidden || *shown == CURSOR)
        );
    }

    #[test]
    fn scrolled_in_line_is_located_only_after_its_frame_is_painted() {
        let content: String = (0..50).map(|index| format!("строка {index}\n")).collect();
        let mut editor = editor("fresh", &content);
        let mut painter = Painter::new();
        let line = |painter: &Painter, editor: &Editor| {
            painter
                .locate(60.0, 90.0, tall(5), 1.0, editor)
                .map(|cursor| cursor.line)
        };
        let mut pixels = vec![0; WIDTH * tall(5)];
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &TextDecorations::default(), None, None),
            true,
        );
        assert_eq!(line(&painter, &editor), Some(4));

        editor.apply(Command::Scroll(7.0));
        assert_eq!(line(&painter, &editor), None);
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &TextDecorations::default(), None, None),
            true,
        );
        assert_eq!(line(&painter, &editor), Some(11));
    }

    #[test]
    fn edited_line_is_repainted() {
        let mut editor = editor("edited", "было\nвторая");
        let mut painter = Painter::new();
        let frame = |painter: &mut Painter, editor: &Editor| {
            render(
                painter,
                (editor, &TextDecorations::default()),
                (WIDTH, 4, 1.0),
                false,
            )
        };
        let before = frame(&mut painter, &editor);
        editor.apply(Command::SelectAll);
        editor.apply(Command::Insert("стало\nвторая".into()));
        editor.apply(Command::Place {
            cursor: Cursor { line: 0, column: 0 },
            select: false,
        });
        let after = frame(&mut painter, &editor);

        assert_ne!(after, before);
        assert_eq!(after, frame(&mut Painter::new(), &editor));
    }

    #[test]
    fn reused_painter_matches_a_fresh_one_after_shifts_scrolls_and_edits() {
        let line = format!("\tначало {} конец", "середина\t".repeat(60));
        let content = format!("{line}\nкороткая\n").repeat(40);
        let mut editor = editor("sequence", &content);
        let mut painter = Painter::new();
        let place = |line, column| Command::Place {
            cursor: Cursor { line, column },
            select: false,
        };
        for (step, command) in [
            Command::Shift(40.0),
            Command::Shift(300.0),
            Command::Shift(-250.0),
            Command::Scroll(7.4),
            place(8, 120),
            Command::Type("правка".into()),
            Command::NewLine,
            Command::Undo,
            Command::Shift(-90.0),
            Command::Delete(Motion::WordLeft),
            Command::Scroll(-3.0),
            Command::Shift(500.0),
        ]
        .into_iter()
        .enumerate()
        {
            editor.apply(command);
            let frame = |painter: &mut Painter| {
                render(
                    painter,
                    (&editor, &TextDecorations::default()),
                    (WIDTH, 6, 1.0),
                    true,
                )
            };

            assert!(
                frame(&mut painter) == frame(&mut Painter::new()),
                "шаг {step}"
            );
        }
    }

    #[test]
    fn text_typed_at_the_end_of_a_laid_line_is_painted() {
        let mut painter = Painter::new();
        // Строка ровно во всю ширину кадра: её окно без сдвига кончается вместе с ней.
        let cells = (WIDTH as f32 / painter.cell_width(1.0)).ceil() as usize;
        let mut editor = editor("tail", &"x".repeat(cells));
        let frame = |painter: &mut Painter, editor: &Editor| {
            render(
                painter,
                (editor, &TextDecorations::default()),
                (WIDTH, 4, 1.0),
                true,
            )
        };
        frame(&mut painter, &editor);
        editor.apply(Command::Move {
            motion: Motion::LineEnd,
            select: false,
        });
        editor.apply(Command::Type("конец".into()));
        editor.apply(Command::Shift(20.0));
        let reused = frame(&mut painter, &editor);

        assert!(reused.contains(&CURSOR));
        assert!(reused == frame(&mut Painter::new(), &editor));
    }

    #[test]
    fn edit_left_of_a_shifted_window_moves_its_characters() {
        let mut editor = editor("anchor", &format!("a\t{}", "x".repeat(300)));
        let mut painter = Painter::new();
        let paint = |painter: &mut Painter, editor: &Editor| {
            painter.pane(
                &mut whole(&mut vec![0; WIDTH * tall(3)], WIDTH),
                1.0,
                (Some(editor), &TextDecorations::default(), None, None),
                true,
            );
        };
        editor.apply(Command::Shift(100.0));
        paint(&mut painter, &editor);
        // Таб поглощает вставленный символ: ячейки букв x те же, а их номера растут на один.
        editor.apply(Command::Type("b".into()));
        paint(&mut painter, &editor);
        let mut fresh = Painter::new();
        paint(&mut fresh, &editor);

        for x in [60.0, 200.0, 399.0] {
            let cell = |painter: &Painter| painter.cell(x, 5.0, tall(3), 1.0, &editor);
            assert_eq!(cell(&painter), cell(&fresh), "точка {x}");
        }
    }

    #[test]
    fn click_on_the_line_numbers_of_a_shifted_view_does_not_depend_on_the_cache() {
        let mut editor = editor("gutter-click", &format!("{}\nabc", "x".repeat(300)));
        let mut painter = Painter::new();
        let paint = |painter: &mut Painter, editor: &Editor| {
            painter.pane(
                &mut whole(&mut vec![0; WIDTH * tall(3)], WIDTH),
                1.0,
                (Some(editor), &TextDecorations::default(), None, None),
                true,
            );
        };
        editor.apply(Command::Shift(72.0));
        paint(&mut painter, &editor);
        editor.apply(Command::Shift(-9.0));
        paint(&mut painter, &editor);
        let mut fresh = Painter::new();
        paint(&mut fresh, &editor);

        for x in [0.0, 10.0, 20.0, 300.0] {
            for y in [5.0, 30.0] {
                let found = |painter: &Painter| {
                    (
                        painter.locate(x, y, tall(3), 1.0, &editor),
                        painter.cell(x, y, tall(3), 1.0, &editor),
                    )
                };
                assert_eq!(found(&painter), found(&fresh), "точка {x}, {y}");
            }
        }
        // За концом короткой строки, уехавшей за левый край, - её последний символ.
        assert_eq!(
            painter.cell(300.0, 30.0, tall(3), 1.0, &editor),
            Some(Cursor { line: 1, column: 2 })
        );
    }

    #[test]
    fn cursor_beyond_the_laid_columns_is_not_drawn() {
        let mut editor = editor("beyond", &"x".repeat(500));
        editor.apply(Command::Place {
            cursor: Cursor {
                line: 0,
                column: 400,
            },
            select: false,
        });
        let mut pixels = vec![0; WIDTH * tall(3)];
        Painter::new().pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &TextDecorations::default(), None, None),
            true,
        );

        assert!(
            !pixels
                .chunks(WIDTH)
                .any(|row| row[NUMBERS..].contains(&CURSOR))
        );
    }

    #[test]
    fn click_outside_the_text_is_not_located() {
        let editor = editor("outside", "текст");
        let mut painter = Painter::new();
        painter.pane(
            &mut whole(&mut vec![0; WIDTH * tall(3)], WIDTH),
            1.0,
            (Some(&editor), &TextDecorations::default(), None, None),
            true,
        );
        let locate = |x, y| painter.locate(x, y, tall(3), 1.0, &editor);

        assert_eq!(locate(0.0, 0.0), Some(Cursor { line: 0, column: 0 }));
        assert_eq!(locate(399.0, 10.0), Some(Cursor { line: 0, column: 5 }));
        assert_eq!(locate(399.0, 50.0), Some(Cursor { line: 0, column: 5 }));
        assert_eq!(locate(100.0, 65.0), None);
        assert_eq!(locate(100.0, -1.0), None);
    }

    #[test]
    fn fractional_scroll_shifts_the_frame_by_pixels() {
        let mut editor = editor("fraction", "один\nдва\nтри\nчетыре\nпять\nшесть");
        let whole = paint(&editor, 6);
        editor.apply(Command::Scroll(0.5));
        let shifted = paint(&editor, 6);
        let (half, text) = (ROW / 2, ROW * 4 * WIDTH);

        assert_eq!(shifted[..text], whole[half * WIDTH..][..text]);
    }

    #[test]
    fn position_a_rounding_error_below_a_line_draws_that_line() {
        let mut editor = editor("rounding", "один\nдва\nтри\nчетыре");
        editor.apply(Command::Scroll(2.0));
        let exact = paint(&editor, 4);
        editor.apply(Command::Scroll(-1e-14));

        assert!(editor.top() < 2.0);
        assert_eq!(paint(&editor, 4), exact);
    }

    #[test]
    fn line_longer_than_the_frame_reaches_its_right_edge() {
        let editor = editor("wide", &"x".repeat(500));
        for scale in [1.0, 1.5] {
            let mut pixels = vec![0; WIDTH * 100];
            Painter::new().pane(
                &mut whole(&mut pixels, WIDTH),
                scale,
                (Some(&editor), &TextDecorations::default(), None, None),
                true,
            );
            let mut edge = pixels[..WIDTH * 20]
                .chunks(WIDTH)
                .flat_map(|row| &row[WIDTH - 20..]);

            assert!(edge.any(|&pixel| pixel != BACKGROUND), "масштаб {scale}");
        }
    }

    #[test]
    fn frame_lower_than_a_line_is_painted_without_panic() {
        let editor = editor("low", "текст");
        let mut pixels = vec![0; WIDTH * 5];
        Painter::new().pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &TextDecorations::default(), None, None),
            true,
        );

        assert!(pixels.iter().all(|&pixel| pixel != 0));
    }

    #[test]
    fn search_matches_are_highlighted_under_the_text() {
        let editor = editor("marks", "раз два\nтри\n");
        let mut painter = Painter::new();
        let frame = |painter: &mut Painter, decor: &TextDecorations| {
            render(painter, (&editor, decor), (WIDTH, 4, 1.0), false)
        };
        let plain = frame(&mut painter, &TextDecorations::default());
        let decor = TextDecorations {
            marks: Arc::new(vec![(0, 4, 7), (1, 0, 3)]),
            ..TextDecorations::default()
        };
        let marked = frame(&mut painter, &decor);
        let found = Theme::DARK.found;

        assert_ne!(plain, marked);
        assert!(area(&marked, 0, 0..WIDTH).contains(&found));
        assert!(area(&marked, 1, 0..WIDTH).contains(&found));
        assert!(!area(&marked, 2, 0..WIDTH).contains(&found));
        assert!(!plain.contains(&found));
    }

    #[test]
    fn note_is_drawn_after_the_end_of_its_line() {
        let editor = editor("note", "раз\nдва\n");
        let mut painter = Painter::new();
        let frame = |painter: &mut Painter, decor: &TextDecorations| {
            render(painter, (&editor, decor), (WIDTH, 4, 1.0), false)
        };
        let plain = frame(&mut painter, &TextDecorations::default());
        let decor = TextDecorations {
            note: Some((1, "подпись".into())),
            ..TextDecorations::default()
        };
        let noted = frame(&mut painter, &decor);

        // Первая строка и начало второй не изменились, правее текста второй появилась подпись.
        assert_eq!(area(&plain, 0, 0..WIDTH), area(&noted, 0, 0..WIDTH));
        assert_eq!(area(&plain, 1, 0..90), area(&noted, 1, 0..90));
        assert_ne!(area(&plain, 1, 90..WIDTH), area(&noted, 1, 90..WIDTH));
    }

    #[test]
    fn seek_finds_the_character_at_a_cell() {
        let chars = || ["ab\tcd\t\te"].into_iter();

        assert_eq!(seek(chars(), 0), (0, 0));
        assert_eq!(seek(chars(), 2), (2, 2));
        // Ячейки 2-3 занимает таб: ближайший символ не левее третьей начинается в четвёртой.
        assert_eq!(seek(chars(), 3), (3, 4));
        assert_eq!(seek(chars(), 8), (6, 8));
        assert_eq!(seek(chars(), 12), (7, 12));
        // За концом строки: число символов и ячейка за последним.
        assert_eq!(seek(chars(), 99), (8, 13));
        // Куски без табов проходятся целиком и останавливаются на искомой ячейке.
        let chunks = || ["abc", "d\te", "fgh"].into_iter();
        assert_eq!(seek(chunks(), 2), (2, 2));
        assert_eq!(seek(chunks(), 5), (5, 8));
        assert_eq!(seek(chunks(), 9), (6, 9));
        assert_eq!(seek(chunks(), 99), (9, 12));
    }
}
