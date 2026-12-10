//! Текст редактора: видимые строки и геометрия попадания указателя в текст и в знаки;
//! раскладка строки с фоном и подчёркиваниями - `row`, колонка номеров с её знаками - `gutter`,
//! подсказки в коде - `inlay`.

use crate::paint::{kit, *};

mod gutter;
mod inlay;
mod row;

pub use gutter::MethodSign;
pub(in crate::paint) use gutter::{FOLD, GIT, MARK, TEXT_PAD, digits, gutter_width, margin};
use inlay::draw_inlays;
pub(in crate::paint) use row::{
    backgrounds, fold_badge_span, folded_more, lay_piece, lay_row, underlines,
};
use row::{note_left, paint_tokens};

/// Разложенное окно строки файла.
pub(in crate::paint) struct Row {
    pub(in crate::paint) number: LaidOutLines,
    pub(in crate::paint) text: LaidOutLines,
    /// Символы строки, разложенные в `text`: с номера `from`, запрошено `limit` штук.
    pub(in crate::paint) source: String,
    pub(in crate::paint) from: usize,
    pub(in crate::paint) limit: usize,
    /// Ячейка, с которой начинается символ `from`.
    pub(in crate::paint) from_cell: usize,
    /// Номер текста (`Buffer::revision`), при котором окно разложено.
    pub(in crate::paint) revision: u64,
    /// Участки цветов окна с токенами сервера поверх.
    pub(in crate::paint) painted: Option<MergedColors>,
    /// Подсказки перед символами окна: под них оно раздвинуто.
    pub(in crate::paint) inlays: Vec<pepe_core::Inlay>,
}

/// Участки цветов окна строки с токенами сервера поверх и то, из чего они сложены: номер текста,
/// участки грамматики строки и токены файла. Ссылки держат прежние участки и токены живыми:
/// новые не займут их адрес, и сравнение по адресу не ошибётся.
pub(in crate::paint) struct MergedColors {
    revision: u64,
    tints: Arc<[crate::syntax::Span]>,
    tokens: Arc<[crate::semantic::Token]>,
    spans: Vec<crate::syntax::Span>,
}

impl Row {
    /// Показывает ли окно ячейки от `start` до `end` строки `index` в её нынешнем виде.
    pub(in crate::paint) fn shows(
        &self,
        editor: &Editor,
        index: usize,
        start: usize,
        end: usize,
    ) -> bool {
        let (buffer, window) = (editor.buffer(), self.from..self.from + self.limit);
        // Символ не уже ячейки: `limit` символов занимают не меньше `limit` ячеек.
        let reaches = buffer.line_len(index) <= window.end || self.from_cell + self.limit >= end;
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
    pub(in crate::paint) fn stop(&self, column: usize, cell: f32) -> f32 {
        let within = column
            .saturating_sub(self.from)
            .min(self.text.stops.len() - 1);

        self.from_cell as f32 * cell + self.text.stops[within]
    }
}

/// Ячейка строки, в которой стоит курсор.
pub fn cursor_column(editor: &Editor) -> f64 {
    let cursor = editor.cursor();
    let before = editor.buffer().line(cursor.line, 0..cursor.column);
    let (_, cell) = seek([&*before].into_iter(), usize::MAX);

    (cell + inlay::cells_before(editor, cursor)) as f64
}

/// Номер первого символа текста из кусков `chunks`, который начинается в ячейке не левее
/// `cell`, и его ячейка; если такого нет - число символов и ячейка за последним из них. Символ
/// занимает одну ячейку, таб тянется до ячейки, кратной `TAB_WIDTH`.
pub(in crate::paint) fn seek<'a>(
    chunks: impl Iterator<Item = &'a str>,
    cell: usize,
) -> (usize, usize) {
    let tab = TAB_WIDTH as usize;
    let mut at = (0, 0);
    for chunk in chunks {
        if at.1 >= cell {
            break;
        }
        // Кусок без табов проходится счётом символов, без шага по каждому.
        if !chunk.contains('\t') {
            let step = chunk.chars().count().min(cell - at.1);
            at = (at.0 + step, at.1 + step);
            continue;
        }
        for ch in chunk.chars() {
            if at.1 >= cell {
                break;
            }
            at = (
                at.0 + 1,
                if ch == '\t' {
                    (at.1 / tab + 1) * tab
                } else {
                    at.1 + 1
                },
            );
        }
    }

    at
}

/// Позиция области просмотра в целых пикселях:
/// первая видимая строка и её часть, ушедшая за верхний край.
pub(in crate::paint) fn origin(editor: &Editor, scale: f32) -> (usize, usize) {
    rows_from(editor.top(), line_height(scale))
}

/// Первая видимая строка списка с дробным верхом `top` (в строках высотой `line` пикселей) и
/// её часть в пикселях, ушедшая за верхний край.
pub(in crate::paint) fn rows_from(top: f64, line: usize) -> (usize, usize) {
    let offset = (top * line as f64).round() as usize;

    (offset / line, offset % line)
}

/// Ряд строки файла на экране: номер строки, верх, разложенное окно, ширина колонки номеров,
/// сдвиг текста влево, ширина символа и высота строки. У перенесённой строки ряд - её часть:
/// `lead` - отступ продолжения в пикселях, `first` и `last` - первый ли это ряд строки
/// и последний ли.
pub(in crate::paint) struct VisibleRow<'a> {
    pub(in crate::paint) index: usize,
    pub(in crate::paint) top: i32,
    pub(in crate::paint) row: &'a Row,
    pub(in crate::paint) gutter: f32,
    pub(in crate::paint) shift: f32,
    pub(in crate::paint) cell: f32,
    pub(in crate::paint) height: usize,
    pub(in crate::paint) lead: f32,
    pub(in crate::paint) first: bool,
    pub(in crate::paint) last: bool,
}

impl VisibleRow<'_> {
    /// Граница символа `column` от левого края кадра.
    pub(in crate::paint) fn stop(&self, column: usize) -> f32 {
        self.gutter + self.lead - self.shift + self.row.stop(column, self.cell)
    }

    /// Задевает ли ряд место строки от символа `from` до `to`: у ряда, за которым идёт
    /// продолжение строки, его конец - уже следующий ряд.
    pub(in crate::paint) fn meets(&self, from: usize, to: usize) -> bool {
        let (start, end) = (self.row.from, self.row.from + self.row.limit);

        self.first && self.last || (to > start && (from < end || self.last))
    }
}

impl Painter {
    pub(in crate::paint) fn text(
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
            Target::Sign(line) | Target::Fold(line) => Some(line),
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
            let plate_lit = self_hover == Target::Plate(index);
            let line = |left: f32, right: f32| Rect {
                left,
                top: at.top,
                width: right - left,
                height: line_height,
            };
            let folded = (editor.folds())
                .binary_search_by_key(&index, |fold| fold.head)
                .is_ok();
            let foldable = (decor.foldable)
                .binary_search_by_key(&index, |fold| fold.0)
                .is_ok();
            if (folded || foldable) && at.first {
                let right = gutter - TEXT_PAD * scale;
                spots.push((line(right - FOLD * scale, right), Target::Fold(index)));
            }
            let contract = (decor
                .contracts
                .binary_search_by_key(&index, |mark| mark.line))
            .is_ok();
            if (contract || decor.method_sign(index).is_some()) && at.first {
                let left = gutter - (MARK + GIT + FOLD + TEXT_PAD) * scale;
                spots.push((line(left, left + MARK * scale), Target::Sign(index)));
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
                spots.push((line(left, right), Target::Plate(index)));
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
        // Щелчок по подсказке - к символу после неё.
        if let Some(column) = inlay::under(row, x, self.rows_for.3) {
            return Some(Cursor { line, column });
        }
        let stops = &row.text.stops;
        let right = stops.partition_point(|&stop| stop < x);
        let column = match (right.checked_sub(1), stops.get(right)) {
            (Some(left), Some(stop)) if x - stops[left] < stop - x => left,
            (Some(left), None) => left,
            _ => right,
        };
        // Конец ряда, за которым идёт продолжение строки, - уже начало следующего ряда.
        let column = match last {
            true => column,
            false => column.min(row.limit.saturating_sub(1)),
        };

        Some(Cursor {
            line,
            column: row.from + column,
        })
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
        let last = editor.buffer().line_len(line).saturating_sub(1);

        Some(Cursor {
            line,
            column: (row.from + column).min(last),
        })
    }

    /// Строка файла под точкой, положение точки от начала разложенного окна её ряда, само окно
    /// и последний ли это ряд строки.
    pub(in crate::paint) fn row(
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

/// Первый символ ряда `piece` строки `index`: ключ его окна среди разложенных.
fn start_of(editor: &Editor, index: usize, piece: usize) -> usize {
    piece
        .checked_sub(1)
        .map_or(0, |piece| editor.breaks(index)[piece])
}

#[cfg(test)]
pub(in crate::paint) mod tests {
    use std::time::Instant;

    use pepe_core::{Command, Motion};

    use super::*;
    use crate::paint::tests::{editor, whole};
    use crate::syntax::Class;

    const BACKGROUND: u32 = Theme::DARK.background;
    const CURSOR: u32 = Theme::DARK.cursor;
    const SELECTION: u32 = Theme::DARK.selection;
    const TEXT: u32 = Theme::DARK.text;
    const DIM: u32 = Theme::DARK.dim;
    /// Колонка номеров строк в файле до 99 строк.
    const NUMBERS: usize = 44;

    pub(in crate::paint) const WIDTH: usize = 400;
    pub(in crate::paint) const ROW: usize = LINE_HEIGHT as usize;

    /// Высота кадра в `rows` строк текста.
    pub(in crate::paint) fn tall(rows: usize) -> usize {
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

    pub(in crate::paint) fn paint(editor: &Editor, rows: usize) -> Vec<u32> {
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

    /// Редактор `content` с переносом строк по ширине кадра, кадр в десять рядов и список
    /// нарисованного в нём.
    fn wrapped(painter: &mut Painter, name: &str, content: &str) -> Editor {
        let mut editor = editor(name, content);
        let columns = painter.text_columns(WIDTH, 1.0, &editor) as usize - 1;
        editor.apply(Command::Wrap(columns));

        editor
    }

    fn drawn_frame(painter: &mut Painter, editor: &Editor) -> Vec<crate::paint::drawn::Drawn> {
        painter.begin();
        render(
            painter,
            (editor, &TextDecorations::default()),
            (WIDTH, 10, 1.0),
            true,
        );

        crate::paint::drawn::list()
    }

    #[test]
    fn wrapped_line_is_numbered_once_and_its_rows_stay_within_the_frame() {
        use crate::paint::drawn;
        let mut painter = Painter::new();
        let long = format!("    {}", "слово ".repeat(30));
        let editor = wrapped(&mut painter, "wrap-rows", &format!("{long}\nдва"));
        let breaks = editor.breaks(0).to_vec();
        assert!(breaks.len() >= 2);
        let list = drawn_frame(&mut painter, &editor);
        assert_eq!(
            drawn::texts(&list, "1").len(),
            1,
            "номер только у первого ряда"
        );
        let two = drawn::text(&list, "2").expect("номер второй строки");
        assert_eq!(two.place.top as usize, (breaks.len() + 1) * ROW);
        let piece = |from: usize, to: usize, row: usize| {
            let text = editor.buffer().line(0, from..to).into_owned();
            let rows = drawn::texts(&list, &text);
            let found = rows
                .iter()
                .find(|drawn| drawn.place.top as usize == row * ROW);

            found.unwrap_or_else(|| panic!("ряд {row}: {text:?}")).place
        };
        let (first, next) = (piece(0, breaks[0], 0), piece(breaks[0], breaks[1], 1));
        let cell = painter.cell_width(1.0);
        let gutter = painter.gutter(&editor, 1.0);
        assert_eq!((first.top, next.top), (0.0, ROW as f32));
        assert_eq!(first.left, gutter);
        assert_eq!(
            next.left,
            gutter + editor.continuation_indent(0) as f32 * cell,
            "отступ продолжения"
        );
        assert_eq!(editor.continuation_indent(0), 6);
        for place in [first, next] {
            assert!(place.right <= WIDTH as f32, "ряд не уходит за край");
        }
    }

    #[test]
    fn click_selection_and_caret_in_a_wrapped_line_follow_its_rows() {
        use crate::paint::drawn::{self, Kind};
        let mut painter = Painter::new();
        let mut editor = wrapped(&mut painter, "wrap-click", &"слово ".repeat(30));
        let breaks = editor.breaks(0).to_vec();
        let cell = f64::from(painter.cell_width(1.0));
        let gutter = f64::from(painter.gutter(&editor, 1.0));
        let lead = editor.continuation_indent(0) as f64;
        drawn_frame(&mut painter, &editor);
        let row = |at: usize| (at * ROW + ROW / 2) as f64;
        let locate = |painter: &Painter, x: f64, y: f64| {
            painter.locate(x, y, tall(10), 1.0, &editor).unwrap().column
        };
        // Щелчок в продолжении строки - символ ряда продолжения; за концом ряда - его последний
        // символ: конец ряда - уже начало следующего.
        let x = gutter + (lead + 2.0) * cell + 1.0;
        assert_eq!(locate(&painter, x, row(1)), breaks[0] + 2);
        assert_eq!(locate(&painter, WIDTH as f64 - 1.0, row(0)), breaks[0] - 1);
        assert_eq!(locate(&painter, gutter, row(1)), breaks[0]);
        // Курсор на разрыве стоит в начале ряда продолжения, а не в конце прежнего ряда.
        let place = |cursor, select| Command::Place { cursor, select };
        let at = |column| Cursor { line: 0, column };
        editor.apply(place(at(breaks[0]), false));
        let list = drawn_frame(&mut painter, &editor);
        let rects = |list: &[drawn::Drawn], color| -> Vec<drawn::Place> {
            (list.iter())
                .filter(|drawn| drawn.kind == Kind::Rect && drawn.color == color)
                .map(|drawn| drawn.place)
                .filter(|place| f64::from(place.left) >= gutter)
                .collect()
        };
        let carets = rects(&list, CURSOR);
        assert_eq!(carets.len(), 1);
        // Заливка встаёт на целые пиксели.
        let near = |drawn: f32, at: f64| (f64::from(drawn) - at).abs() < 1.0;
        assert_eq!(carets[0].top, ROW as f32);
        assert!(near(carets[0].left, gutter + lead * cell));
        // Выделение через разрыв - в обоих рядах: до конца первого и от отступа второго.
        editor.apply(place(at(breaks[0] - 2), false));
        editor.apply(place(at(breaks[0] + 2), true));
        let list = drawn_frame(&mut painter, &editor);
        let selected = rects(&list, SELECTION);
        assert_eq!(selected.len(), 2);
        assert_eq!((selected[0].top, selected[1].top), (0.0, ROW as f32));
        let stop = |column: usize| gutter + column as f64 * cell;
        assert!(near(selected[0].left, stop(breaks[0] - 2)));
        assert!(near(selected[0].right, stop(breaks[0])));
        assert!(near(selected[1].left, gutter + lead * cell));
        assert!(near(selected[1].right, gutter + (lead + 2.0) * cell));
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

    /// Колонки кадра, в которых курсор нарисован в каждой позиции строки `line` из `len` символов.
    fn cursor_columns(
        editor: &mut Editor,
        painter: &mut Painter,
        line: usize,
        len: usize,
    ) -> Vec<usize> {
        (0..=len)
            .map(|column| {
                editor.apply(Command::Place {
                    cursor: Cursor { line, column },
                    select: false,
                });
                let mut pixels = vec![0; WIDTH * tall(5)];
                painter.pane(
                    &mut whole(&mut pixels, WIDTH),
                    1.0,
                    (Some(editor), &TextDecorations::default(), None, None),
                    true,
                );
                // Левее текста цвета курсора - черта и номер строки курсора.
                let text = painter.gutter(editor, 1.0) as usize;
                let row = &pixels[line * ROW * WIDTH..][..WIDTH];
                let x = text
                    + row[text..]
                        .iter()
                        .position(|&pixel| pixel == CURSOR)
                        .unwrap();
                let y = (line * ROW + ROW / 2) as f64;

                assert_eq!(
                    painter.locate(x as f64, y, tall(5), 1.0, editor),
                    Some(Cursor { line, column })
                );

                x
            })
            .collect()
    }

    #[test]
    fn cursor_advances_one_cell_per_character_and_to_the_tab_stop() {
        let mut editor = editor("cells", "привет\nя🙂z\nя\tz");
        let mut painter = Painter::new();
        let plain = cursor_columns(&mut editor, &mut painter, 0, 6);
        let cell = (plain[6] - plain[0]) as f32 / 6.0;
        let cells = |columns: Vec<usize>| -> Vec<f32> {
            columns
                .iter()
                .map(|&x| ((x - plain[0]) as f32 / cell).round())
                .collect()
        };

        // Курсор в начале строки стоит вплотную к левому краю её первой буквы.
        editor.apply(Command::Place {
            cursor: Cursor { line: 1, column: 0 },
            select: false,
        });
        let mut pixels = vec![0; WIDTH * tall(5)];
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &TextDecorations::default(), None, None),
            true,
        );
        let ink = (plain[0] - 4..WIDTH)
            .find(|&x| (0..ROW).any(|y| pixels[y * WIDTH + x] != BACKGROUND))
            .unwrap();
        assert!(
            (plain[0]..plain[0] + 3).contains(&ink),
            "{ink} и {}",
            plain[0]
        );

        assert_eq!(cells(plain.clone()), [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(
            cells(cursor_columns(&mut editor, &mut painter, 1, 3)),
            [0.0, 1.0, 2.0, 3.0]
        );
        assert_eq!(
            cells(cursor_columns(&mut editor, &mut painter, 2, 3)),
            [0.0, 1.0, 4.0, 5.0]
        );
    }

    #[test]
    fn click_picks_the_nearest_boundary_also_in_a_scrolled_frame() {
        let mut editor = editor("click", "раз\nдва\nтри\nпривет мир\nпять\nшесть\nсемь");
        let mut painter = Painter::new();
        let stops = cursor_columns(&mut editor, &mut painter, 3, 10);
        editor.apply(Command::Scroll(2.5));
        painter.pane(
            &mut whole(&mut vec![0; WIDTH * tall(5)], WIDTH),
            1.0,
            (Some(&editor), &TextDecorations::default(), None, None),
            true,
        );
        // Строка 3 при прокрутке на 2.5 строки занимает пиксели с 11 по 32.
        let locate = |x: f64| painter.locate(x, 20.0, tall(5), 1.0, &editor).unwrap();
        let (left, right) = (stops[6] as f64, stops[7] as f64);

        assert_eq!(locate(left + 1.0), Cursor { line: 3, column: 6 });
        assert_eq!(locate(right - 1.0), Cursor { line: 3, column: 7 });
        assert_eq!(locate(0.0), Cursor { line: 3, column: 0 });
        assert_eq!(
            painter
                .locate(left, 5.0, tall(5), 1.0, &editor)
                .unwrap()
                .line,
            2
        );
    }

    #[test]
    fn selection_covers_exactly_the_selected_characters_and_line_breaks() {
        let content = "первая\nвторая\n\nчетвёртая";
        let mut painter = Painter::new();
        let mut plain = editor("stops", content);
        let second = cursor_columns(&mut plain, &mut painter, 1, 6);
        let fourth = cursor_columns(&mut plain, &mut painter, 3, 9);
        let cell = second[1] - second[0];

        let mut editor = editor("selection", content);
        let mut place = |line, column, select| {
            let cursor = Cursor { line, column };
            editor.apply(Command::Place { cursor, select });
        };
        place(1, 3, false);
        place(3, 2, true);
        let mut pixels = vec![0; WIDTH * tall(5)];
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &TextDecorations::default(), None, None),
            true,
        );
        // Колонки кадра, закрашенные выделением в верхнем ряду пикселей строки `line`.
        let selected = |line: usize| -> Vec<usize> {
            (0..WIDTH)
                .filter(|x| pixels[line * ROW * WIDTH + x] == SELECTION)
                .collect()
        };
        // Левый край и ширина сплошной закрашенной полосы.
        let band = |line: usize| {
            let columns = selected(line);
            let left = columns[0];
            assert_eq!(columns, (left..left + columns.len()).collect::<Vec<_>>());

            (left, columns.len())
        };
        // Ширина ячейки дробная, поэтому полоса из целого числа ячеек может быть шире на пиксель.
        let cells =
            |width: usize, count: usize| (count * cell..=count * cell + count).contains(&width);

        assert!(selected(0).is_empty());
        assert_eq!(band(1).0, second[3]);
        assert!(cells(band(1).1, 4), "{:?}", band(1));
        assert_eq!(band(2).0, second[0]);
        assert!(cells(band(2).1, 1), "{:?}", band(2));
        assert_eq!(band(3), (fourth[0], fourth[2] - fourth[0]));
        // Буквы нарисованы поверх выделения.
        let letters = area(&pixels, 1, second[3]..second[6]);
        assert!(letters.iter().any(|&pixel| pixel != SELECTION));
        assert!(!letters.contains(&BACKGROUND));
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
    fn shifted_view_slides_the_text_under_the_line_numbers() {
        let line = format!("начало{}x", " ".repeat(244));
        let mut editor = editor("shifted", &format!("{line}\n{line}"));
        let mut painter = Painter::new();
        let gutter = cursor_columns(&mut editor, &mut painter, 0, 0)[0];
        let cell = painter.cell_width(1.0);
        let frame = |painter: &mut Painter, editor: &Editor| {
            render(
                painter,
                (editor, &TextDecorations::default()),
                (WIDTH, 4, 1.0),
                false,
            )
        };
        // Колонки кадра правее номеров, в которых на первой строке что-то нарисовано.
        let ink = |pixels: &[u32]| -> Vec<usize> {
            let back = pixels[WIDTH - 1];
            (gutter..WIDTH)
                .filter(|&x| (0..ROW).any(|y| pixels[y * WIDTH + x] != back))
                .collect()
        };
        let still = frame(&mut painter, &editor);
        editor.apply(Command::Shift(250.0));
        let shifted = frame(&mut painter, &editor);

        // Номера строк стоят на месте, слово "начало" уехало под них, а символ из колонки 250
        // встал вплотную к ним.
        assert_eq!(area(&shifted, 0, 0..gutter), area(&still, 0, 0..gutter));
        assert!(ink(&still).len() > 3 * cell as usize);
        let letter = ink(&shifted);
        assert!(
            !letter.is_empty() && letter.len() <= cell.ceil() as usize,
            "{letter:?}"
        );
        assert!(letter[0] - gutter <= 2, "{letter:?}");
        // Кадр переиспользованного отрисовщика совпадает с кадром свежего.
        assert_eq!(shifted, frame(&mut Painter::new(), &editor));
        // Клик попадает в символ с учётом сдвига.
        let x = f64::from(gutter as f32 + 3.0 * cell + 1.0);
        assert_eq!(
            painter.cell(x, 5.0, tall(3), 1.0, &editor),
            Some(Cursor {
                line: 0,
                column: 250
            })
        );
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
    fn cursor_and_selection_stay_out_of_the_line_numbers() {
        let mut editor = editor("under", &"x".repeat(200));
        let mut painter = Painter::new();
        let gutter = cursor_columns(&mut editor, &mut painter, 0, 0)[0];
        editor.apply(Command::Place {
            cursor: Cursor {
                line: 0,
                column: 30,
            },
            select: true,
        });
        editor.apply(Command::Shift(28.5));
        let mut pixels = vec![0; WIDTH * tall(3)];
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &TextDecorations::default(), None, None),
            true,
        );
        let row = &pixels[..WIDTH];

        // В колонках номеров цвета курсора - только черта и номер строки курсора.
        assert!(!row[..gutter].contains(&SELECTION) && !row[NUMBERS..gutter].contains(&CURSOR));
        assert!(row[gutter..].contains(&SELECTION) && row[gutter..].contains(&CURSOR));
        editor.apply(Command::Shift(10.0));
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &TextDecorations::default(), None, None),
            true,
        );
        let row = &pixels[..WIDTH];
        assert!(!row.contains(&SELECTION) && !row[NUMBERS..].contains(&CURSOR));
    }

    #[test]
    fn cursor_column_counts_a_tab_as_its_stop() {
        let mut editor = editor("columns", "я\tz конец");
        editor.apply(Command::Place {
            cursor: Cursor { line: 0, column: 3 },
            select: false,
        });
        let mut painter = Painter::new();

        assert_eq!(cursor_column(&editor), 5.0);
        let gutter = painter.gutter(&editor, 1.0);
        assert_eq!(gutter, 90.0);
        assert_eq!(
            painter.text_columns(WIDTH, 1.0, &editor),
            f64::from((WIDTH as f32 - gutter) / painter.cell_width(1.0))
        );
    }

    #[test]
    fn gutter_signs_are_hit_in_their_columns() {
        let editor = editor("signs", "a {\nb\n}");
        let decor = TextDecorations {
            foldable: Arc::new(vec![(0, 2)]),
            method_signs: Arc::new(vec![MethodSign {
                line: 1,
                up: true,
                inherited: false,
                tip: "".into(),
            }]),
            ..TextDecorations::default()
        };
        let mut painter = Painter::new();
        render(&mut painter, (&editor, &decor), (WIDTH, 4, 1.0), false);
        let height = tall(4);
        // Номера 44, знак реализаций 18, git-полоса 8, свёртка 14, отступ 6.
        assert!(height > 30);
        let at = |x, y| painter.hits().at((x, y)).map(|hit| (hit.target, hit.role));
        let (sign, text) = (kit::Role::Button, kit::Role::Text);
        assert_eq!(at(77.0, 10.0), Some((Target::Fold(0), sign)));
        assert_eq!(at(69.0, 10.0), Some((Target::Text, text)));
        assert_eq!(at(85.0, 10.0), Some((Target::Text, text)));
        assert_eq!(at(53.0, 30.0), Some((Target::Sign(1), sign)));
        assert_eq!(at(43.0, 30.0), Some((Target::Text, text)));
        assert_eq!(at(63.0, 30.0), Some((Target::Text, text)));
        assert_eq!(painter.gutter(&editor, 1.0), 90.0);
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
    fn cell_is_the_character_under_the_point() {
        let mut editor = editor("cell", "foo(бар");
        let mut painter = Painter::new();
        let stops = cursor_columns(&mut editor, &mut painter, 0, 7);
        let cell = |x: usize| {
            painter
                .cell(x as f64, 5.0, tall(5), 1.0, &editor)
                .unwrap()
                .column
        };

        // Правая половина последней буквы слова - всё ещё эта буква, а не скобка за ней.
        assert_eq!(cell(stops[3] - 1), 2);
        assert_eq!(cell(stops[3] + 1), 3);
        assert_eq!(cell(0), 0);
        assert_eq!(cell(WIDTH - 1), 6);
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
    fn syntax_spans_color_their_bytes_also_in_a_shifted_view() {
        let mut editor = editor("tint", &format!("{}fn я\n", "ж".repeat(60)));
        let mut painter = Painter::new();
        let frame = |painter: &mut Painter, editor: &Editor, decor: &TextDecorations| {
            render(painter, (editor, decor), (WIDTH, 3, 1.0), false)
        };
        // Свой цвет слова: у Графита цвет ключевого слова совпадает с цветом строки статуса.
        let keyword = 0x00ff00;
        let mut theme = Theme::DARK;
        theme.syntax[0] = keyword;
        painter.set_theme(theme);
        assert!(!frame(&mut painter, &editor, &TextDecorations::default()).contains(&keyword));

        // Слово `fn` стоит после 60 двухбайтовых букв: байты 120..122.
        let decor = TextDecorations {
            tints: Some(Arc::new(vec![
                [(120, 122, Class::Keyword)].into(),
                Arc::new([]),
            ])),
            ..TextDecorations::default()
        };
        assert!(!frame(&mut painter, &editor, &decor).contains(&keyword));
        editor.apply(Command::Shift(55.0));
        let shifted = frame(&mut painter, &editor, &decor);
        // Буквы вне участка - цвета текста: у тонких букв нет пикселя полного покрытия, поэтому
        // ищется красный канал ярче номеров строк (у зелёного слова его нет).
        assert!(shifted.contains(&keyword));
        assert!(
            area(&shifted, 0, 0..WIDTH)
                .iter()
                .any(|&pixel| pixel >> 16 > 0xc0)
        );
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

    /// Кадр редактора `editor` шириной `width` в десять рядов при масштабе `scale` с подписью
    /// `note` у строки `line` и подпись в списке нарисованного: строка, начатая её автором.
    fn noted(
        painter: &mut Painter,
        editor: &Editor,
        (line, note): (usize, &str),
        (width, scale): (usize, f32),
    ) -> Option<crate::paint::drawn::Drawn> {
        use crate::paint::drawn::Kind;
        let decor = TextDecorations {
            note: Some((line, note.into())),
            ..TextDecorations::default()
        };
        painter.begin();
        render(painter, (editor, &decor), (width, 10, scale), false);
        let list = crate::paint::drawn::list();

        list.into_iter().find(
            |drawn| matches!(&drawn.kind, Kind::Text { text, .. } if text.starts_with("Мария")),
        )
    }

    #[test]
    fn long_note_is_cut_with_an_ellipsis_at_the_right_edge_and_shown_whole_as_a_tip() {
        use crate::paint::drawn::Kind;
        let note = format!(
            "Мария Котова, 01.01.2024 · {}",
            "длинное сообщение ".repeat(20)
        );
        let editor = editor("note-long", "раз\nдва\n");
        for scale in [1.0, 1.5, 2.0] {
            let mut painter = Painter::new();
            let width = 2 * WIDTH;
            let drawn = noted(&mut painter, &editor, (1, &note), (width, scale)).unwrap();
            let Kind::Text { text, .. } = &drawn.kind else {
                unreachable!()
            };
            assert!(text.ends_with('…') && text.chars().count() < note.chars().count());
            assert!(
                drawn.place.right <= bar_left(width, scale) as f32,
                "при {scale}"
            );
            assert_eq!(drawn.place.top as usize / line_height(scale), 1);
            let tip = (painter.hits().find(Target::Note(1))).and_then(|hit| hit.tip.clone());
            assert_eq!(tip, Some(Tip::Text(note.as_str().into())));
        }
        // Короткая подпись - целиком, без многоточия.
        let mut painter = Painter::new();
        let short = "Мария Котова, 01.01.2024 · правка";
        let drawn = noted(&mut painter, &editor, (1, short), (WIDTH, 1.0)).unwrap();
        assert_eq!(
            drawn.kind,
            Kind::Text {
                text: short.into(),
                family: "Onest",
                weight: 400
            }
        );
    }

    #[test]
    fn note_is_not_drawn_without_room_for_twelve_signs() {
        let mut painter = Painter::new();
        let probe = editor("note-room", "x");
        let columns = painter.text_columns(WIDTH, 1.0, &probe) as usize;
        let note = "Мария Котова, 01.01.2024 · правка";
        // Конец строки - за 14 символов до края: после отступа в 4 места меньше 12 символов.
        let tight = editor("note-tight", &"ж".repeat(columns - 14));
        assert!(noted(&mut painter, &tight, (0, note), (WIDTH, 1.0)).is_none());
        assert!(painter.hits().find(Target::Note(0)).is_none());
        let roomy = editor("note-roomy", &"ж".repeat(columns - 30));
        assert!(noted(&mut painter, &roomy, (0, note), (WIDTH, 1.0)).is_some());
    }

    #[test]
    fn note_of_a_wrapped_line_stands_in_its_last_row_within_the_edge() {
        let mut painter = Painter::new();
        // Последний ряд строки короткий: подписи хватает места.
        let editor = wrapped(
            &mut painter,
            "note-wrap",
            &format!("{}конец", "слово ".repeat(30)),
        );
        let rows = editor.breaks(0).len();
        let last = editor.buffer().line_len(0) - editor.breaks(0)[rows - 1];
        assert!(rows >= 2 && last < 20);
        let note = format!("Мария Котова, 01.01.2024 · {}", "сообщение ".repeat(20));
        let drawn = noted(&mut painter, &editor, (0, &note), (WIDTH, 1.0)).unwrap();
        assert_eq!(drawn.place.top as usize / ROW, rows, "последний ряд строки");
        assert!(drawn.place.right <= bar_left(WIDTH, 1.0) as f32);
    }

    /// Критерии приёмки этапов 2 и 4: `cargo test --release -- --ignored --nocapture`.
    /// Медиана, p99 и худший из замеров.
    fn spread(times: &mut [f64]) -> (f64, f64, f64) {
        times.sort_by(f64::total_cmp);
        let count = times.len();

        (times[count / 2], times[count * 99 / 100], times[count - 1])
    }

    #[test]
    #[ignore = "замер бюджета кадра: cargo test --release -- --ignored"]
    fn frame_fits_the_budget() {
        const BUDGET: f64 = 8.3;
        let (width, height) = (1920, 1013);
        let line = "    let value = compute(index, &mut state); // комментарий к строке";
        let files = [
            ("обычные строки", format!("{line}\n").repeat(300_000)),
            (
                "строки шире окна",
                format!("{}\n", line.repeat(30)).repeat(10_000),
            ),
            // Токены по всей длине: наложение не должно идти по всей строке.
            (
                "длинные строки с токенами",
                format!("{}\n", line.repeat(3_000)).repeat(300),
            ),
        ];
        let mut pixels = vec![0; width * height];
        let page = page(height, 1.0) as f64;
        for (kind, content) in files {
            let mut painter = Painter::new();
            let mut editor = editor("budget", &content);
            let lines = editor.buffer().line_count() as f64;
            // Подсветка, токены сервера и замечание на каждой строке.
            let count = editor.buffer().line_count();
            let spans: Arc<[crate::syntax::Span]> = [
                (4, 7, Class::Keyword),
                (16, 23, Class::Function),
                (43, 80, Class::Comment),
            ]
            .into();
            let token = |line, start, length| crate::semantic::Token {
                line,
                start,
                length,
                class: Class::Type,
            };
            let decor = TextDecorations {
                tints: Some(Arc::new(vec![spans; count])),
                tokens: Some(
                    (0..count)
                        .flat_map(|index| {
                            let repeats = editor.buffer().line_len(index) / line.chars().count();
                            (0..repeats.max(1)).flat_map(move |at| {
                                let at = at * line.chars().count();
                                [token(index, at + 8, 5), token(index, at + 24, 5)]
                            })
                        })
                        .collect(),
                ),
                problems: Arc::new((0..count).map(|line| (line, 4, 7, line % 2 == 0)).collect()),
                ..TextDecorations::default()
            };
            // Прокрутка идёт кадр за кадром, поэтому в бюджет должен попасть p99;
            // кадр со всеми новыми строками одиночный, для него проверяется медиана.
            for (name, step, sustained) in [
                ("доезд", 0.3, true),
                ("скролл", 3.3, true),
                ("страница", page, false),
                ("прыжок", 7919.5 * 131.0, false),
            ] {
                let mut times: Vec<f64> = (0..300)
                    .map(|_| {
                        let target = (editor.top() + step) % lines;
                        editor.apply(Command::Scroll(target - editor.top()));
                        let started = Instant::now();
                        painter.begin();
                        painter.pane(
                            &mut whole(&mut pixels, width),
                            1.0,
                            (Some(&editor), &decor, None, None),
                            true,
                        );

                        started.elapsed().as_secs_f64() * 1e3
                    })
                    .collect();
                let (median, p99, _) = spread(&mut times);
                println!("{kind}, {name}: медиана {median:.2} мс, p99 {p99:.2} мс");

                let checked = if sustained { p99 } else { median };
                assert!(checked < BUDGET, "{kind}, {name}: {checked:.2} мс");
            }
            // Прокрутка вбок туда и обратно в пределах длины строки.
            let room = editor.buffer().line_len(0) as f64 - 60.0;
            let mut step = 3.3;
            let mut times: Vec<f64> = (0..300)
                .map(|_| {
                    if !(0.0..=room).contains(&(editor.left() + step)) {
                        step = -step;
                    }
                    editor.apply(Command::Shift(step));
                    let started = Instant::now();
                    painter.begin();
                    painter.pane(
                        &mut whole(&mut pixels, width),
                        1.0,
                        (Some(&editor), &decor, None, None),
                        true,
                    );

                    started.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            let (median, p99, worst) = spread(&mut times);
            println!(
                "{kind}, вбок: медиана {median:.2} мс, p99 {p99:.2} мс, худший кадр {worst:.2} мс"
            );
            assert!(p99 < BUDGET, "{kind}, вбок: {p99:.2} мс");

            // Страница при области просмотра, сдвинутой к концу строк: все строки кадра новые.
            editor.apply(Command::Shift(room - editor.left()));
            let mut times: Vec<f64> = (0..300)
                .map(|_| {
                    let target = (editor.top() + page) % lines;
                    editor.apply(Command::Scroll(target - editor.top()));
                    let started = Instant::now();
                    painter.begin();
                    painter.pane(
                        &mut whole(&mut pixels, width),
                        1.0,
                        (Some(&editor), &decor, None, None),
                        true,
                    );

                    started.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            let (median, p99, _) = spread(&mut times);
            println!("{kind}, страница при сдвиге: медиана {median:.2} мс, p99 {p99:.2} мс");
            assert!(
                median < BUDGET,
                "{kind}, страница при сдвиге: {median:.2} мс"
            );

            // Правка в середине файла: сначала при сдвиге к концу строк, затем без сдвига.
            let middle = (lines / 2.0) as usize;
            editor.apply(Command::Scroll(middle as f64 - editor.top()));
            let cursor = Cursor {
                line: middle + 5,
                column: 10,
            };
            editor.apply(Command::Place {
                cursor,
                select: false,
            });
            for name in ["правка при сдвиге", "правка"] {
                let mut times: Vec<f64> = (0..300)
                    .map(|_| {
                        let started = Instant::now();
                        editor.apply(Command::Type("я".into()));
                        painter.pane(
                            &mut whole(&mut pixels, width),
                            1.0,
                            (Some(&editor), &decor, None, None),
                            true,
                        );

                        started.elapsed().as_secs_f64() * 1e3
                    })
                    .collect();
                let (median, p99, _) = spread(&mut times);
                println!("{kind}, {name}: медиана {median:.2} мс, p99 {p99:.2} мс");

                assert!(median < BUDGET, "{kind}, {name}: {median:.2} мс");
                editor.apply(Command::Shift(-editor.left()));
            }
        }
    }

    #[test]
    fn folded_plate_is_hit_where_it_is_drawn() {
        use crate::paint::{Painter, Target, TextDecorations, tests};
        let mut editor = tests::editor("plate.php", "<?php\nfunction a() {\n    x();\n}\nb();\n");
        editor.apply(pepe_core::Command::Fold(1, 3));
        let mut painter = Painter::new();
        let (width, height) = (600, 200);
        let mut pixels = vec![0; width * height];
        let mut canvas = tests::whole(&mut pixels, width);
        painter.pane(
            &mut canvas,
            1.0,
            (Some(&editor), &TextDecorations::default(), None, None),
            false,
        );
        let line = crate::paint::line_height(1.0) as f64;
        let y = line * 1.5;
        let gutter = f64::from(painter.laid_gutter());
        let cell = f64::from(painter.cell_width(1.0));
        // Конец текста "function a() {" и подпись после него - на плашке.
        let inside = gutter + 16.0 * cell;
        let at = |x, y| painter.hits().at((x, y)).map(|hit| hit.target);
        let (plate, text) = (Some(Target::Plate(1)), Some(Target::Text));
        assert_eq!(at(inside, y), plate);
        assert_eq!(at(gutter + cell, y), plate);
        // Правее подписи и на несвёрнутой строке плашки нет.
        assert_eq!(at(gutter + 60.0 * cell, y), text);
        assert_eq!(at(gutter + cell, line * 2.5), text);
        assert!(height > 0);
    }

    #[test]
    fn click_in_the_pane_with_keys_hits_its_own_text_after_the_other_pane_is_drawn() {
        use crate::paint::{Painter, TextDecorations, tests};
        let long = tests::editor("long.php", "<?php\n$value = some_function($argument);\n");
        let short = tests::editor("short.php", "<?php\n$a;\n");
        let mut painter = Painter::new();
        let (width, height) = (600, 200);
        let mut pixels = vec![0; width * height];
        let decor = TextDecorations::default();
        let parts = |editor| (Some(editor), &decor, None, None);
        // Клавиши у правой панели с длинной строкой, слева - короткая.
        painter.side(true);
        painter.pane(
            &mut tests::whole(&mut pixels, width),
            1.0,
            parts(&long),
            true,
        );
        painter.other_pane(&mut tests::whole(&mut pixels, width), 1.0, parts(&short));
        let y = crate::paint::line_height(1.0) as f64 * 1.5;
        let end = |painter: &Painter, editor: &pepe_core::Editor| {
            painter.locate(f64::from(width as u32 - 20), y, height, 1.0, editor)
        };
        let column = long.buffer().line_len(1);
        assert_eq!(
            end(&painter, &long),
            Some(pepe_core::Cursor { line: 1, column })
        );
        // Клавиши ушли в левую панель: щелчок попадает в её текст без перерисовки.
        painter.side(false);
        let column = short.buffer().line_len(1);
        assert_eq!(
            end(&painter, &short),
            Some(pepe_core::Cursor { line: 1, column })
        );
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
