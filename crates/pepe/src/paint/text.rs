//! Текст редактора: раскладка видимых строк, фон, подчёркивания, колонка номеров с её
//! знаками и геометрия попадания указателя в текст и в знаки.

use super::*;

/// Разложенное окно строки файла.
pub(super) struct Row {
    pub(super) number: Laid,
    pub(super) text: Laid,
    /// Символы строки, разложенные в `text`: с номера `from`, запрошено `limit` штук.
    pub(super) source: String,
    pub(super) from: usize,
    pub(super) limit: usize,
    /// Ячейка, с которой начинается символ `from`.
    pub(super) from_cell: usize,
    /// Номер текста (`Buffer::revision`), при котором окно разложено.
    pub(super) revision: u64,
    /// Участки цветов окна с токенами сервера поверх.
    pub(super) painted: Option<Painted>,
}

/// Участки цветов окна строки с токенами сервера поверх и то, из чего они сложены: номер текста,
/// участки грамматики строки и токены файла. Ссылки держат прежние участки и токены живыми:
/// новые не займут их адрес, и сравнение по адресу не ошибётся.
pub(super) struct Painted {
    revision: u64,
    tints: Arc<[crate::syntax::Span]>,
    tokens: Arc<[crate::semantic::Token]>,
    spans: Vec<crate::syntax::Span>,
}

impl Row {
    /// Показывает ли окно ячейки от `start` до `end` строки `index` в её нынешнем виде.
    pub(super) fn shows(&self, editor: &Editor, index: usize, start: usize, end: usize) -> bool {
        let (buffer, window) = (editor.buffer(), self.from..self.from + self.limit);
        // Символ не уже ячейки: `limit` символов занимают не меньше `limit` ячеек.
        let reaches = buffer.line_len(index) <= window.end || self.from_cell + self.limit >= end;
        // Окно не с начала строки зависит от всего текста левее него: от него отсчитаны и номер
        // первого символа, и его ячейка. Такое окно годится только для того же текста.
        let anchored = self.from == 0 || self.revision == buffer.revision();

        self.from_cell <= start
            && reaches
            && anchored
            && buffer.line_is(index, window, &self.source)
    }

    /// Положение символа `column` в пикселях от начала строки файла; для символа вне окна -
    /// ближайший край окна.
    pub(super) fn stop(&self, column: usize, cell: f32) -> f32 {
        let within = column
            .saturating_sub(self.from)
            .min(self.text.stops.len() - 1);

        self.from_cell as f32 * cell + self.text.stops[within]
    }
}

/// Ширина колонки номеров строк редактора в ячейках: пробел, цифры и место знаков.
pub fn gutter_cells(editor: &Editor) -> usize {
    let digits = editor.buffer().line_count().ilog10() as usize + 1;

    1 + digits + GUTTER.len()
}

/// Ячейка строки, в которой стоит курсор.
pub fn cursor_column(editor: &Editor) -> f64 {
    let cursor = editor.cursor();
    let before = editor.buffer().line(cursor.line, 0..cursor.column);
    let (_, cell) = seek([&*before].into_iter(), usize::MAX);

    cell as f64
}

/// Номер первого символа текста из кусков `chunks`, который начинается в ячейке не левее
/// `cell`, и его ячейка; если такого нет - число символов и ячейка за последним из них. Символ
/// занимает одну ячейку, таб тянется до ячейки, кратной `TAB_WIDTH`.
pub(super) fn seek<'a>(chunks: impl Iterator<Item = &'a str>, cell: usize) -> (usize, usize) {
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
pub(super) fn origin(editor: &Editor, scale: f32) -> (usize, usize) {
    rows_from(editor.top(), line_height(scale))
}

/// Первая видимая строка списка с дробным верхом `top` (в строках высотой `line` пикселей) и
/// её часть в пикселях, ушедшая за верхний край.
pub(super) fn rows_from(top: f64, line: usize) -> (usize, usize) {
    let offset = (top * line as f64).round() as usize;

    (offset / line, offset % line)
}

/// Строка файла на экране: номер, верх, разложенное окно, ширина колонки номеров, сдвиг
/// текста влево, ширина символа и высота строки.
pub(super) struct OnScreen<'a> {
    pub(super) index: usize,
    pub(super) top: i32,
    pub(super) row: &'a Row,
    pub(super) gutter: f32,
    pub(super) shift: f32,
    pub(super) cell: f32,
    pub(super) height: usize,
}

impl OnScreen<'_> {
    /// Граница символа `column` от левого края кадра.
    pub(super) fn stop(&self, column: usize) -> f32 {
        self.gutter - self.shift + self.row.stop(column, self.cell)
    }
}

/// Раскладывает строку `index`, если разложенное окно не показывает ячеек `cells` в её
/// нынешнем виде. При сдвиге окно раскладывается с запасом по краям, чтобы следующий сдвиг его
/// не раскладывал заново, и с ячейки, кратной ширине таба: от неё шейпер считает позиции табов
/// так же, как от начала строки.
pub(super) fn lay_row(
    rows: &mut HashMap<usize, Row>,
    fonts: &mut FontSystem,
    editor: &Editor,
    index: usize,
    (start, end): (usize, usize),
    (digits, scale): (usize, f32),
) {
    if rows
        .get(&index)
        .is_some_and(|row| row.shows(editor, index, start, end))
    {
        return;
    }
    let buffer = editor.buffer();
    let margin = if start == 0 { 0 } else { (end - start) / 4 };
    let aligned = start.saturating_sub(margin) / TAB_WIDTH as usize * TAB_WIDTH as usize;
    let (from, from_cell) = seek(buffer.line_chunks(index), aligned);
    let limit = end + margin - from_cell.min(end);
    let source = buffer.line(index, from..from + limit).into_owned();
    let number = shape(fonts, &format!(" {:>digits$}{GUTTER}", index + 1), scale);
    let text = shape(fonts, &source, scale);
    let row = Row {
        number,
        text,
        revision: buffer.revision(),
        painted: None,
        source,
        from,
        limit,
        from_cell,
    };
    rows.insert(index, row);
}

/// Кладёт в окно `row` строки `index` её участки `tints` с токенами `tokens` поверх, если там
/// сложены не они: в кадре наложение считается только после смены текста, цветов или токенов.
fn paint_tokens(
    row: Option<&mut Row>,
    buffer: &pepe_core::Buffer,
    index: usize,
    tints: &Arc<[crate::syntax::Span]>,
    tokens: &Arc<[crate::semantic::Token]>,
) {
    let Some(row) = row else {
        return;
    };
    let revision = buffer.revision();
    if (row.painted.as_ref()).is_some_and(|painted| {
        painted.revision == revision
            && Arc::ptr_eq(&painted.tints, tints)
            && Arc::ptr_eq(&painted.tokens, tokens)
    }) {
        return;
    }
    let run = crate::semantic::on_line(tokens, index);
    if run.is_empty() {
        row.painted = None;
        return;
    }
    // Накладывается только разложенное окно строки.
    let base = buffer.line_byte(index, row.from) as u32;
    let column = buffer.line_utf16(index, row.from);
    let spans = crate::semantic::overlay(tints, run, &row.source, base, column);
    row.painted = Some(Painted {
        revision,
        tints: Arc::clone(tints),
        tokens: Arc::clone(tokens),
        spans,
    });
}

/// Фоны строки под текстом: изменённая строка, вхождения поиска, слово-ссылка, выделение.
pub(super) fn backgrounds(
    canvas: &mut Canvas,
    at: &OnScreen,
    editor: &Editor,
    decor: &Decor,
    theme: &Theme,
    scale: f32,
) {
    let (index, top, height) = (at.index, at.top, at.height);
    let width = canvas.area.width as f32;
    if decor.changed.binary_search(&index).is_ok() {
        canvas.fill(at.gutter, width, top, height, theme.changed);
    }
    let marks = &decor.marks[decor.marks.partition_point(|&(line, ..)| line < index)..];
    for &(_, from, to) in marks.iter().take_while(|mark| mark.0 == index) {
        canvas.fill(at.stop(from), at.stop(to), top, height, theme.found);
    }
    if let Some((_, from, to)) = decor.link.filter(|link| link.0 == index) {
        // Слово-ссылка: лёгкий фон и черта под ним.
        let thick = scale.ceil() as usize;
        let under = top + height as i32 - 2 * thick as i32;
        canvas.fill(at.stop(from), at.stop(to), top, height, theme.shown);
        canvas.fill(at.stop(from), at.stop(to), under, thick, theme.text);
    }
    if let Some((from, to)) = editor.selection()
        && (from.line..=to.line).contains(&index)
    {
        let left = match index == from.line {
            true => at.stop(from.column),
            false => at.gutter,
        };
        // Выделенный перевод строки показан ещё одной ячейкой.
        let right = match index == to.line {
            true => at.stop(to.column),
            false => at.stop(usize::MAX) + at.cell,
        };
        canvas.fill(left, right, top, height, theme.selection);
    }
}

/// Волны замечаний под строкой; конец за пределом строки - до её конца.
pub(super) fn underlines(
    canvas: &mut Canvas,
    at: &OnScreen,
    problems: &[(usize, usize, usize, bool)],
    theme: &Theme,
    scale: f32,
) {
    let found = &problems[problems.partition_point(|&(line, ..)| line < at.index)..];
    for &(_, from, to, error) in found.iter().take_while(|place| place.0 == at.index) {
        let color = if error { theme.error } else { theme.warning };
        let right = at
            .stop(to)
            .min(at.stop(usize::MAX))
            .max(at.stop(from) + at.cell);
        let bottom = at.top + at.height as i32;
        wave(canvas, at.stop(from), right, bottom, scale, color);
    }
}

/// Колонка номеров строки: номер поверх уехавших под него текста, выделения и курсора, знак
/// перехода между интерфейсом и реализацией и знак свёртки (вниз - развёрнуто, вправо -
/// свёрнуто; под свёрнутой строкой черта: ниже неё скрыты строки).
pub(super) fn gutter(
    canvas: &mut Canvas,
    (fonts, glyphs, labels): (&mut FontSystem, &mut SwashCache, &mut labels::Labels),
    at: &OnScreen,
    editor: &Editor,
    decor: &Decor,
    theme: &Theme,
    scale: f32,
) {
    let (index, top, height, cell) = (at.index, at.top, at.height, at.cell);
    canvas.fill(0.0, at.gutter, top, height, theme.background);
    draw(canvas, fonts, glyphs, &at.row.number, 0.0, top, theme.dim);
    let folded = (editor.folds())
        .binary_search_by_key(&index, |fold| fold.0)
        .is_ok();
    let foldable = (decor.foldable)
        .binary_search_by_key(&index, |fold| fold.0)
        .is_ok();
    if folded {
        let thick = scale.ceil() as usize;
        let under = top + height as i32 - thick as i32;
        canvas.fill(at.gutter, canvas.area.width as f32, under, thick, theme.dim);
    }
    // Стрелка вниз - к реализациям, вверх - к методу интерфейса.
    let down = (decor
        .contracts
        .get(decor.contracts.partition_point(|mark| mark.line < index)))
    .is_some_and(|mark| mark.line == index);
    if down || decor.ups.binary_search(&index).is_ok() {
        let size = (height as f32 - 4.0 * scale).min(MARK * cell);
        let left = at.gutter - MARK_LEFT * cell;
        let above = top + ((height as f32 - size) / 2.0) as i32;
        canvas.round(
            (left, left + size),
            above,
            size as usize,
            size / 2.0,
            theme.success,
        );
        let sign = labels::label(
            labels,
            fonts,
            Face::Code,
            if down { "↓" } else { "↑" },
            scale,
        );
        let x = left + (size - cell) / 2.0;
        draw(canvas, fonts, glyphs, sign, x, top, theme.background);
    }
    if folded || foldable {
        let sign = labels::label(
            labels,
            fonts,
            Face::Code,
            if folded { "▸" } else { "▾" },
            scale,
        );
        draw(
            canvas,
            fonts,
            glyphs,
            sign,
            at.gutter - FOLD * cell,
            top,
            theme.dim,
        );
    }
}

impl Painter {
    pub(super) fn text(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        editor: &Editor,
        decor: &Decor,
        caret: bool,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let cell = self.cell_width(scale);
        let buffer = editor.buffer();
        let digits = buffer.line_count().ilog10() as usize + 1;
        let Self {
            fonts,
            glyphs,
            rows,
            rows_for,
            labels,
            ..
        } = self;
        let laid_for = (width, scale, digits, cell);
        if *rows_for != laid_for {
            rows.clear();
            *rows_for = laid_for;
        }
        let line_height = line_height(scale);
        let status_top = text_height(height, scale);
        let (first, hidden) = origin(editor, scale);
        let count = (status_top + hidden)
            .div_ceil(line_height)
            .min(editor.rows() - first);
        // Строки файла в рядах экрана: свёрнутые строки пропущены.
        let lines: Vec<usize> = (first..first + count)
            .map(|row| editor.line_at(row))
            .collect();
        let cursor = editor.cursor();
        // Сдвиг текста влево в целых пикселях и видимые ячейки строки: от `start` до `end`.
        let shift = (editor.left() as f32 * cell).round();
        let cells = (
            (shift / cell) as usize,
            ((shift + width as f32) / cell).ceil() as usize,
        );
        rows.retain(|index, _| lines.binary_search(index).is_ok());
        for (place, index) in lines.into_iter().enumerate() {
            lay_row(rows, fonts, editor, index, cells, (digits, scale));
            let tinted = (decor.tints.as_ref()).and_then(|tints| tints.get(index));
            if let (Some(tints), Some(tokens)) = (tinted, &decor.tokens) {
                paint_tokens(rows.get_mut(&index), buffer, index, tints, tokens);
            }
            let row = &rows[&index];
            let at = OnScreen {
                index,
                top: (place * line_height) as i32 - hidden as i32,
                row,
                gutter: row.number.width,
                shift,
                cell,
                height: line_height,
            };
            backgrounds(canvas, &at, editor, decor, &theme, scale);
            let origin = at.gutter - shift + row.from_cell as f32 * cell;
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
            // Подпись строки стоит после её конца, если конец строки попал в разложенное окно.
            if let Some((_, text)) = decor.note.as_ref().filter(|(line, _)| *line == index)
                && buffer.line_len(index) <= row.from + row.limit
            {
                let left = at.stop(usize::MAX) + NOTE_GAP * cell;
                let laid = labels::label(labels, fonts, Face::Code, text.as_str(), scale);
                draw(canvas, fonts, glyphs, laid, left, at.top, theme.dim);
            }
            let laid = row.from..row.from + row.text.stops.len();
            if caret && cursor.line == index && laid.contains(&cursor.column) {
                let left = at.stop(cursor.column);
                let thick = (CURSOR_WIDTH * scale).round().max(1.0);
                canvas.fill(left, left + thick, at.top, line_height, theme.cursor);
            }
            let painter = (&mut *fonts, &mut *glyphs, &mut *labels);
            gutter(canvas, painter, &at, editor, decor, &theme, scale);
        }
    }

    /// Строка метода, знак перехода к методу интерфейса которого стоит под точкой.
    pub fn up_at(
        &self,
        (x, y): (f64, f64),
        height: usize,
        scale: f32,
        editor: &Editor,
        decor: &Decor,
    ) -> Option<usize> {
        let (line, _, row) = self.row(x, y, height, scale, editor)?;
        let sign = self.sign_zone(row).contains(&x);

        (sign && decor.ups.binary_search(&line).is_ok()).then_some(line)
    }

    /// Имя интерфейса или его метода, знак реализаций которого стоит под точкой.
    pub fn contract_at(
        &self,
        (x, y): (f64, f64),
        height: usize,
        scale: f32,
        editor: &Editor,
        decor: &Decor,
    ) -> Option<(usize, usize)> {
        let (line, _, row) = self.row(x, y, height, scale, editor)?;
        if !self.sign_zone(row).contains(&x) {
            return None;
        }
        let at = decor.contracts.partition_point(|mark| mark.line < line);
        let mark = decor.contracts.get(at).filter(|mark| mark.line == line)?;

        Some((mark.line, mark.column))
    }

    /// Свёртка, знак которой стоит под точкой: точка на знаке в колонке номеров строк.
    pub fn fold_at(
        &self,
        (x, y): (f64, f64),
        height: usize,
        scale: f32,
        editor: &Editor,
        decor: &Decor,
    ) -> Option<(usize, usize)> {
        let (line, _, row) = self.row(x, y, height, scale, editor)?;
        let gutter = f64::from(row.number.width);
        let sign = gutter - f64::from(FOLD * self.rows_for.3)..gutter;
        let find = |folds: &'_ [(usize, usize)]| {
            let at = folds.binary_search_by_key(&line, |fold| fold.0).ok()?;

            folds.get(at).copied()
        };
        let (folded, foldable) = (find(editor.folds()), || find(&decor.foldable));

        sign.contains(&x)
            .then(|| folded.or_else(foldable))
            .flatten()
    }

    /// Место знаков интерфейса в колонке номеров строки `row`, в пикселях по горизонтали.
    pub(super) fn sign_zone(&self, row: &Row) -> std::ops::Range<f64> {
        let cell = self.rows_for.3;
        let left = f64::from(row.number.width - MARK_LEFT * cell);

        left..left + f64::from(MARK * cell)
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
        let (line, x, row) = self.row(x, y, height, scale, editor)?;
        let stops = &row.text.stops;
        let right = stops.partition_point(|&stop| stop < x);
        let column = match (right.checked_sub(1), stops.get(right)) {
            (Some(left), Some(stop)) if x - stops[left] < stop - x => left,
            (Some(left), None) => left,
            _ => right,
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
        let (line, x, row) = self.row(x, y, height, scale, editor)?;
        let stops = &row.text.stops;
        let right = stops.partition_point(|&stop| stop <= x);
        let column = right.saturating_sub(1).min(stops.len().saturating_sub(2));
        let last = editor.buffer().line_len(line).saturating_sub(1);

        Some(Cursor {
            line,
            column: (row.from + column).min(last),
        })
    }

    /// Строка файла под точкой, положение точки от начала разложенного окна строки и само окно.
    pub(super) fn row(
        &self,
        x: f64,
        y: f64,
        height: usize,
        scale: f32,
        editor: &Editor,
    ) -> Option<(usize, f32, &Row)> {
        if y < 0.0 || y as usize >= text_height(height, scale) {
            return None;
        }
        let (first, hidden) = origin(editor, scale);
        let row = (first + (y as usize + hidden) / line_height(scale)).min(editor.rows() - 1);
        let line = editor.line_at(row);
        let row = self.rows.get(&line)?;
        let cell = self.rows_for.3;
        let shift = (editor.left() as f32 * cell).round();
        // Точка на номерах строк считается стоящей на их правом краю: левее него окно из кэша
        // и свежее окно могут начинаться с разных символов.
        let gutter = row.number.width;
        let x = (x as f32).max(gutter) - gutter + shift - row.from_cell as f32 * cell;

        Some((line, x, row))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
