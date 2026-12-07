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

/// Колонки слева от текста при масштабе 1: номера (не уже `NUMBERS`, номер прижат к правому
/// краю с отступом), знак реализаций, git-полоса, знак свёртки, отступ текста.
const NUMBERS: f32 = 44.0;
const NUMBER_PAD: f32 = 2.0;
const MARK: f32 = 18.0;
const GIT: f32 = 8.0;
const FOLD: f32 = 14.0;
const TEXT_PAD: f32 = 6.0;

/// Ширина колонки номеров строк файла с номерами из `digits` цифр шириной `cell`.
fn numbers(digits: usize, scale: f32, cell: f32) -> f32 {
    (NUMBERS * scale).max(digits as f32 * cell + NUMBER_PAD * scale)
}

/// Левый край текста: ширина колонок номеров и знаков.
pub(super) fn gutter_width(digits: usize, scale: f32, cell: f32) -> f32 {
    numbers(digits, scale, cell) + (MARK + GIT + FOLD + TEXT_PAD) * scale
}

/// Число цифр в номерах строк редактора.
pub(super) fn digits(editor: &Editor) -> usize {
    editor.buffer().line_count().ilog10() as usize + 1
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
    scale: f32,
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
    let number = shape(fonts, &(index + 1).to_string(), scale);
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

/// Фоны строки под текстом: изменённая строка, плашка свёрнутого (под указателем, `lit`, -
/// ярче), вхождения поиска, слово-ссылка, выделение.
pub(super) fn backgrounds(
    canvas: &mut Canvas,
    at: &OnScreen,
    (editor, decor): (&Editor, &Decor),
    (theme, lit): (&Theme, bool),
    scale: f32,
) {
    let (index, top, height) = (at.index, at.top, at.height);
    let width = canvas.area.width as f32;
    if index == editor.cursor().line {
        canvas.fill(0.0, width, top, height, theme.current);
    }
    if decor.changed.binary_search(&index).is_ok() {
        canvas.fill(at.gutter, width, top, height, theme.changed);
    }
    // Свёрнутая строка - на плашке от начала текста до подписи о скрытых строках.
    if let Some(more) = folded_more(editor, index) {
        let (left, right) = plate_span(at, &more, scale);
        let fill = if lit { FILL_ACTIVE } else { FILL_SELECTED };
        let plate = blend(theme.background, theme.text, fill);
        let inset = super::size(1.0, scale);
        canvas.round(
            (left, right),
            top + inset as i32,
            height - 2 * inset,
            PLATE_PAD * scale,
            plate,
        );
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

/// Колонки номеров и знаков строки поверх уехавших под них текста, выделения и курсора: номер
/// (у строки курсора - цветом `accent`, слева черта), знак перехода между интерфейсом и
/// реализацией и знак свёртки (вниз - развёрнуто, вправо - свёрнуто); `lit` - знак строки под
/// указателем.
pub(super) fn margin(
    canvas: &mut Canvas,
    (fonts, glyphs): (&mut FontSystem, &mut SwashCache),
    at: &OnScreen,
    (editor, decor): (&Editor, &Decor),
    (theme, signs, lit): (&Theme, &mut (f32, HashMap<char, Laid>), bool),
    scale: f32,
) {
    let (index, top, height) = (at.index, at.top, at.height);
    let current = index == editor.cursor().line;
    let fill = if current {
        theme.current
    } else {
        theme.background
    };
    canvas.fill(0.0, at.gutter, top, height, fill);
    let number_color = if current {
        let thick = super::size(2.0, scale);
        canvas.fill(0.0, thick as f32, top, height, theme.accent);

        theme.accent
    } else {
        theme.dim
    };
    let column = at.gutter - (MARK + GIT + FOLD + TEXT_PAD) * scale;
    let number = column - NUMBER_PAD * scale - at.row.number.width;
    draw(
        canvas,
        fonts,
        glyphs,
        &at.row.number,
        number,
        top,
        number_color,
    );
    let folded = (editor.folds())
        .binary_search_by_key(&index, |fold| fold.0)
        .ok();
    let foldable = (decor.foldable)
        .binary_search_by_key(&index, |fold| fold.0)
        .is_ok();
    // Знак под указателем - на подложке, цветом текста.
    let mut sign = |canvas: &mut Canvas, sign: char, left: f32, room: f32, color: u32| {
        let color = match lit {
            true => {
                let place = (left, left + room * scale);
                canvas.round(place, top, height, 4.0 * scale, theme.active);

                theme.text
            }
            false => color,
        };
        let laid = labels::icon(signs, fonts, sign, scale);
        let x = left + (room * scale - laid.width) / 2.0;
        let y = Face::Icon.centered(top, height, scale);
        draw(canvas, fonts, glyphs, laid, x, y, color);
    };
    // Стрелка вниз - к реализациям, вверх - к методу интерфейса.
    let down = (decor
        .contracts
        .get(decor.contracts.partition_point(|mark| mark.line < index)))
    .is_some_and(|mark| mark.line == index);
    if down || decor.ups.binary_search(&index).is_ok() {
        let icon = if down {
            icons::IMPL_DOWN
        } else {
            icons::IMPL_UP
        };
        sign(canvas, icon, column, MARK, theme.success);
    }
    if folded.is_some() || foldable {
        let icon = match folded {
            Some(_) => icons::CHEVRON_RIGHT,
            None => icons::CHEVRON_DOWN,
        };
        sign(canvas, icon, column + (MARK + GIT) * scale, FOLD, theme.dim);
    }
}

/// Подпись о скрытых строках свёрнутой строки, если строка `index` свёрнута.
/// Поле плашки свёрнутого вокруг текста строки и подписи о скрытых строках.
const PLATE_PAD: f32 = 4.0;

/// Левый и правый край плашки свёрнутой строки `at` с подписью `more`: от начала текста
/// строки до конца подписи. По ним и рисуется плашка, и ищется щелчок по ней.
pub(super) fn plate_span(at: &OnScreen, more: &str, scale: f32) -> (f32, f32) {
    let indent = (at.row.source.chars())
        .take_while(|sign| sign.is_whitespace())
        .count();
    let left = at.stop(at.row.from + indent) - PLATE_PAD * scale;

    (left, plate_right(at.stop(usize::MAX), at.cell, more, scale))
}

/// Правый край плашки свёрнутой строки, текст которой кончается в `end`, с подписью `more`
/// через ячейку `cell` после него.
fn plate_right(end: f32, cell: f32, more: &str, scale: f32) -> f32 {
    end + cell * (1 + more.chars().count()) as f32 + PLATE_PAD * scale
}

/// Левый край подписи строки, текст которой кончается в `end`: после плашки свёрнутого с
/// подписью `folded`, если строка свёрнута.
fn note_left(end: f32, cell: f32, folded: Option<&str>, scale: f32) -> f32 {
    let end = folded.map_or(end, |more| plate_right(end, cell, more, scale));

    end + NOTE_GAP * cell
}

pub(super) fn folded_more(editor: &Editor, index: usize) -> Option<String> {
    let at = (editor.folds())
        .binary_search_by_key(&index, |fold| fold.0)
        .ok()?;
    let hidden = editor.folds()[at].1 - index;

    Some(format!("… {hidden} {}", lines_word(hidden)))
}

/// Слово "строка" в числе `count`.
fn lines_word(count: usize) -> &'static str {
    crate::util::plural(count, ["строка", "строки", "строк"])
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
        let digits = digits(editor);
        let lit = match self.hover {
            Hover::Sign(line) => Some(line),
            _ => None,
        };
        let self_hover = self.hover;
        let Self {
            fonts,
            glyphs,
            rows,
            rows_for,
            labels,
            signs,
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
        // Строки файла в рядах экрана: свёрнутые строки пропущены.
        let lines: Vec<usize> = (first..first + count)
            .map(|row| editor.line_at(row))
            .collect();
        let cursor = editor.cursor();
        let gutter = gutter_width(digits, scale, cell);
        // Сдвиг текста влево в целых пикселях и видимые ячейки строки: от `start` до `end`.
        let shift = (editor.left() as f32 * cell).round();
        let cells = (
            (shift / cell) as usize,
            ((shift + width as f32) / cell).ceil() as usize,
        );
        rows.retain(|index, _| lines.binary_search(index).is_ok());
        for (place, index) in lines.into_iter().enumerate() {
            lay_row(rows, fonts, editor, index, cells, scale);
            let tinted = (decor.tints.as_ref()).and_then(|tints| tints.get(index));
            if let (Some(tints), Some(tokens)) = (tinted, &decor.tokens) {
                paint_tokens(rows.get_mut(&index), buffer, index, tints, tokens);
            }
            let row = &rows[&index];
            let at = OnScreen {
                index,
                top: (place * line_height) as i32 - hidden as i32,
                row,
                gutter,
                shift,
                cell,
                height: line_height,
            };
            let plate_lit = self_hover == Hover::Plate(index);
            backgrounds(canvas, &at, (editor, decor), (&theme, plate_lit), scale);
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
            let ends = buffer.line_len(index) <= row.from + row.limit;
            if let Some(more) = folded_more(editor, index).filter(|_| ends) {
                let left = at.stop(usize::MAX) + cell;
                let laid = labels::label(labels, fonts, Face::Code, more, scale);
                draw(canvas, fonts, glyphs, laid, left, at.top, theme.dim);
            }
            // Подпись строки стоит после её конца, если конец строки попал в разложенное окно.
            if let Some((_, text)) = decor.note.as_ref().filter(|(line, _)| *line == index)
                && ends
            {
                let folded = folded_more(editor, index);
                let left = note_left(at.stop(usize::MAX), cell, folded.as_deref(), scale);
                let laid = labels::label(labels, fonts, Face::Caption, text.as_str(), scale);
                let top = Face::Caption.centered(at.top, line_height, scale);
                draw(canvas, fonts, glyphs, laid, left, top, theme.dim);
            }
            let laid = row.from..row.from + row.text.stops.len();
            if caret && cursor.line == index && laid.contains(&cursor.column) {
                let left = at.stop(cursor.column);
                let thick = (CURSOR_WIDTH * scale).round().max(1.0);
                canvas.fill(left, left + thick, at.top, line_height, theme.cursor);
            }
            let painter = (&mut *fonts, &mut *glyphs);
            let theme = (&theme, &mut *signs, lit == Some(index));
            margin(canvas, painter, &at, (editor, decor), theme, scale);
        }
    }

    /// Левый край текста в редакторе `editor`.
    pub fn gutter(&mut self, editor: &Editor, scale: f32) -> f32 {
        gutter_width(digits(editor), scale, self.cell_width(scale))
    }

    /// Левый край текста, при котором разложены строки.
    fn laid_gutter(&self) -> f32 {
        let (_, scale, digits, cell) = self.rows_for;

        gutter_width(digits, scale, cell)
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
        let (line, _, _) = self.row(x, y, height, scale, editor)?;
        let sign = self.sign_zone().contains(&x);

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
        let (line, _, _) = self.row(x, y, height, scale, editor)?;
        if !self.sign_zone().contains(&x) {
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
        let (line, _, _) = self.row(x, y, height, scale, editor)?;
        let right = f64::from(self.laid_gutter() - TEXT_PAD * scale);
        let sign = right - f64::from(FOLD * scale)..right;
        let find = |folds: &'_ [(usize, usize)]| {
            let at = folds.binary_search_by_key(&line, |fold| fold.0).ok()?;

            folds.get(at).copied()
        };
        let (folded, foldable) = (find(editor.folds()), || find(&decor.foldable));

        sign.contains(&x)
            .then(|| folded.or_else(foldable))
            .flatten()
    }

    /// Свёртка, плашка которой стоит под точкой: щелчок по ней разворачивает свёртку.
    pub fn plate_at(
        &self,
        (x, y): (f64, f64),
        height: usize,
        scale: f32,
        editor: &Editor,
    ) -> Option<(usize, usize)> {
        let (line, _, row) = self.row(x, y, height, scale, editor)?;
        let more = folded_more(editor, line)?;
        let cell = self.rows_for.3;
        let at = OnScreen {
            index: line,
            top: 0,
            row,
            gutter: self.laid_gutter(),
            shift: (editor.left() as f32 * cell).round(),
            cell,
            height: 0,
        };
        let (left, right) = plate_span(&at, &more, scale);
        let folds = editor.folds();
        let fold = folds.binary_search_by_key(&line, |fold| fold.0).ok()?;

        (left..right).contains(&(x as f32)).then(|| folds[fold])
    }

    /// Место знаков интерфейса в колонке знаков, в пикселях по горизонтали.
    pub(super) fn sign_zone(&self) -> std::ops::Range<f64> {
        let scale = self.rows_for.1;
        let left = f64::from(self.laid_gutter() - (MARK + GIT + FOLD + TEXT_PAD) * scale);

        left..left + f64::from(MARK * scale)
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
        if y < 0.0 || y as usize >= height {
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
        let gutter = self.laid_gutter();
        let x = (x as f32).max(gutter) - gutter + shift - row.from_cell as f32 * cell;

        Some((line, x, row))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn folded_plate_is_hit_where_it_is_drawn() {
        use crate::paint::{Decor, Painter, tests};
        let mut editor = tests::editor("plate.php", "<?php\nfunction a() {\n    x();\n}\nb();\n");
        editor.apply(pepe_core::Command::Fold(1, 3));
        let mut painter = Painter::new();
        let (width, height) = (600, 200);
        let mut pixels = vec![0; width * height];
        let mut canvas = tests::whole(&mut pixels, width);
        painter.pane(
            &mut canvas,
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            false,
        );
        let line = crate::paint::line_height(1.0) as f64;
        let y = line * 1.5;
        let gutter = f64::from(painter.laid_gutter());
        let cell = f64::from(painter.cell_width(1.0));
        // Конец текста "function a() {" и подпись после него - на плашке.
        let inside = gutter + 16.0 * cell;
        assert_eq!(
            painter.plate_at((inside, y), height, 1.0, &editor),
            Some((1, 3))
        );
        assert_eq!(
            painter.plate_at((gutter + cell, y), height, 1.0, &editor),
            Some((1, 3))
        );
        // Правее подписи и на несвёрнутой строке плашки нет.
        assert_eq!(
            painter.plate_at((gutter + 60.0 * cell, y), height, 1.0, &editor),
            None
        );
        assert_eq!(
            painter.plate_at((gutter + cell, line * 2.5), height, 1.0, &editor),
            None
        );
    }

    #[test]
    fn click_in_the_pane_with_keys_hits_its_own_text_after_the_other_pane_is_drawn() {
        use crate::paint::{Decor, Painter, tests};
        let long = tests::editor("long.php", "<?php\n$value = some_function($argument);\n");
        let short = tests::editor("short.php", "<?php\n$a;\n");
        let mut painter = Painter::new();
        let (width, height) = (600, 200);
        let mut pixels = vec![0; width * height];
        let decor = Decor::default();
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
    fn note_of_a_folded_line_stands_after_its_plate() {
        let (end, cell) = (100.0, 8.0);
        let plate = super::plate_right(end, cell, "… 28 строк", 1.0);
        assert!(super::note_left(end, cell, Some("… 28 строк"), 1.0) > plate);
        assert_eq!(
            super::note_left(end, cell, None, 1.0),
            end + super::NOTE_GAP * cell
        );
    }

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
