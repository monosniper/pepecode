//! Текст редактора: раскладка видимых строк, фон, подчёркивания, колонка номеров с её
//! знаками и геометрия попадания указателя в текст и в знаки.

use crate::paint::{
    kit::{self, Icon, Size},
    *,
};

/// Разложенное окно строки файла.
pub(in crate::paint) struct Row {
    pub(in crate::paint) number: Laid,
    pub(in crate::paint) text: Laid,
    /// Символы строки, разложенные в `text`: с номера `from`, запрошено `limit` штук.
    pub(in crate::paint) source: String,
    pub(in crate::paint) from: usize,
    pub(in crate::paint) limit: usize,
    /// Ячейка, с которой начинается символ `from`.
    pub(in crate::paint) from_cell: usize,
    /// Номер текста (`Buffer::revision`), при котором окно разложено.
    pub(in crate::paint) revision: u64,
    /// Участки цветов окна с токенами сервера поверх.
    pub(in crate::paint) painted: Option<Painted>,
}

/// Участки цветов окна строки с токенами сервера поверх и то, из чего они сложены: номер текста,
/// участки грамматики строки и токены файла. Ссылки держат прежние участки и токены живыми:
/// новые не займут их адрес, и сравнение по адресу не ошибётся.
pub(in crate::paint) struct Painted {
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

        self.from_cell <= start
            && reaches
            && anchored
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

/// Колонки слева от текста при масштабе 1: номера (не уже `NUMBERS`, номер прижат к правому
/// краю с отступом), знак реализаций, git-полоса, знак свёртки, отступ текста.
const NUMBERS: f32 = 44.0;
const NUMBER_PAD: f32 = 2.0;
pub(in crate::paint) const MARK: f32 = 18.0;
pub(in crate::paint) const GIT: f32 = 8.0;
pub(in crate::paint) const FOLD: f32 = 14.0;
pub(in crate::paint) const TEXT_PAD: f32 = 6.0;

/// Ширина колонки номеров строк файла с номерами из `digits` цифр шириной `cell`.
fn numbers(digits: usize, scale: f32, cell: f32) -> f32 {
    (NUMBERS * scale).max(digits as f32 * cell + NUMBER_PAD * scale)
}

/// Левый край текста: ширина колонок номеров и знаков.
pub(in crate::paint) fn gutter_width(digits: usize, scale: f32, cell: f32) -> f32 {
    numbers(digits, scale, cell) + (MARK + GIT + FOLD + TEXT_PAD) * scale
}

/// Число цифр в номерах строк редактора.
pub(in crate::paint) fn digits(editor: &Editor) -> usize {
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

/// Строка файла на экране: номер, верх, разложенное окно, ширина колонки номеров, сдвиг
/// текста влево, ширина символа и высота строки.
pub(in crate::paint) struct OnScreen<'a> {
    pub(in crate::paint) index: usize,
    pub(in crate::paint) top: i32,
    pub(in crate::paint) row: &'a Row,
    pub(in crate::paint) gutter: f32,
    pub(in crate::paint) shift: f32,
    pub(in crate::paint) cell: f32,
    pub(in crate::paint) height: usize,
}

impl OnScreen<'_> {
    /// Граница символа `column` от левого края кадра.
    pub(in crate::paint) fn stop(&self, column: usize) -> f32 {
        self.gutter - self.shift + self.row.stop(column, self.cell)
    }
}

/// Раскладывает строку `index`, если разложенное окно не показывает ячеек `cells` в её
/// нынешнем виде. При сдвиге окно раскладывается с запасом по краям, чтобы следующий сдвиг его
/// не раскладывал заново, и с ячейки, кратной ширине таба: от неё шейпер считает позиции табов
/// так же, как от начала строки.
pub(in crate::paint) fn lay_row(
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
pub(in crate::paint) fn backgrounds(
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
        let inset = crate::paint::size(1.0, scale);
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
pub(in crate::paint) fn underlines(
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
pub(in crate::paint) fn margin(
    canvas: &mut Canvas,
    (fonts, glyphs): (&mut FontSystem, &mut SwashCache),
    at: &OnScreen,
    (editor, decor): (&Editor, &Decor),
    (theme, icons, lit): (&Theme, &mut crate::paint::kit::Rasters, bool),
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
        let thick = crate::paint::size(2.0, scale);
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
        .binary_search_by_key(&index, |fold| fold.head)
        .ok();
    let foldable = (decor.foldable)
        .binary_search_by_key(&index, |fold| fold.0)
        .is_ok();
    // Знак под указателем - на подложке, цветом текста.
    let mut sign =
        |canvas: &mut Canvas, (icon, size): (Icon, Size), left: f32, room: f32, color: u32| {
            let color = match lit {
                true => {
                    let place = (left, left + room * scale);
                    canvas.round(place, top, height, 4.0 * scale, theme.active);

                    theme.text
                }
                false => color,
            };
            let x = left + (room * scale - size.width(scale)) / 2.0;
            icons.draw(
                canvas,
                scale,
                icon,
                size,
                (x, size.top(top, height, scale)),
                color,
            );
        };
    // Стрелка вниз - к реализациям, вверх - к методу интерфейса.
    let down = (decor
        .contracts
        .get(decor.contracts.partition_point(|mark| mark.line < index)))
    .is_some_and(|mark| mark.line == index);
    if down || decor.ups.binary_search(&index).is_ok() {
        let icon = if down { Icon::ImplDown } else { Icon::ImplUp };
        sign(canvas, (icon, Size::S16), column, MARK, theme.success);
    }
    if folded.is_some() || foldable {
        let icon = match folded {
            Some(_) => Icon::ChevronRight,
            None => Icon::ChevronDown,
        };
        let at = column + (MARK + GIT) * scale;
        sign(canvas, (icon, Size::S12), at, FOLD, theme.dim);
    }
}

/// Подпись о скрытых строках свёрнутой строки, если строка `index` свёрнута.
/// Поле плашки свёрнутого вокруг текста строки и подписи о скрытых строках.
const PLATE_PAD: f32 = 4.0;

/// Левый и правый край плашки свёрнутой строки `at` с подписью `more`: от начала текста
/// строки до конца подписи. По ним и рисуется плашка, и ищется щелчок по ней.
pub(in crate::paint) fn plate_span(at: &OnScreen, more: &str, scale: f32) -> (f32, f32) {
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

pub(in crate::paint) fn folded_more(editor: &Editor, index: usize) -> Option<String> {
    let at = (editor.folds())
        .binary_search_by_key(&index, |fold| fold.head)
        .ok()?;
    let hidden = editor.folds()[at].last - index;

    Some(format!("… {hidden} {}", lines_word(hidden)))
}

/// Слово "строка" в числе `count`.
fn lines_word(count: usize) -> &'static str {
    crate::util::plural(count, ["строка", "строки", "строк"])
}

impl Painter {
    pub(in crate::paint) fn text(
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
        // Строки файла в рядах экрана: свёрнутые строки пропущены, высокая строка - одна.
        let mut lines: Vec<usize> = (first..first + count)
            .map(|row| editor.line_at(row))
            .collect();
        lines.dedup();
        let mut shown = Vec::with_capacity(lines.len());
        let cursor = editor.cursor();
        let gutter = gutter_width(digits, scale, cell);
        // Сдвиг текста влево в целых пикселях и видимые ячейки строки: от `start` до `end`.
        let shift = (editor.left() as f32 * cell).round();
        let cells = (
            (shift / cell) as usize,
            ((shift + width as f32) / cell).ceil() as usize,
        );
        rows.retain(|index, _| lines.binary_search(index).is_ok());
        for index in lines {
            lay_row(rows, fonts, editor, index, cells, scale);
            let tinted = (decor.tints.as_ref()).and_then(|tints| tints.get(index));
            if let (Some(tints), Some(tokens)) = (tinted, &decor.tokens) {
                paint_tokens(rows.get_mut(&index), buffer, index, tints, tokens);
            }
            let row = &rows[&index];
            let top = (editor.row_of(index) as i64 - first as i64) * line_height as i64;
            let at = OnScreen {
                index,
                top: (top - hidden as i64) as i32,
                row,
                gutter,
                shift,
                cell,
                height: line_height,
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
            if folded || foldable {
                let right = gutter - TEXT_PAD * scale;
                spots.push((line(right - FOLD * scale, right), Target::Fold(index)));
            }
            let contract = (decor
                .contracts
                .binary_search_by_key(&index, |mark| mark.line))
            .is_ok();
            if contract || decor.ups.binary_search(&index).is_ok() {
                let left = gutter - (MARK + GIT + FOLD + TEXT_PAD) * scale;
                spots.push((line(left, left + MARK * scale), Target::Sign(index)));
            }
            shown.push((index, at.top));
            // Оформленный докблок рисуется поверх своих рядов после строк.
            let doc = editor.rows_of(index) > 1
                && (decor.docs)
                    .binary_search_by_key(&index, |block| block.head)
                    .is_ok();
            if doc {
                let painter = (&mut *fonts, &mut *glyphs);
                let theme = (&theme, &mut *icons, lit == Some(index));
                margin(canvas, painter, &at, (editor, decor), theme, scale);
                continue;
            }
            if let Some(more) = folded_more(editor, index) {
                let (left, right) = plate_span(&at, &more, scale);
                spots.push((line(left, right), Target::Plate(index)));
            }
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
                let laid = kit::label(labels, fonts, Face::Code, more, scale);
                draw(canvas, fonts, glyphs, laid, left, at.top, theme.dim);
            }
            // Подпись строки стоит после её конца, если конец строки попал в разложенное окно.
            if let Some((_, text)) = decor.note.as_ref().filter(|(line, _)| *line == index)
                && ends
            {
                let folded = folded_more(editor, index);
                let left = note_left(at.stop(usize::MAX), cell, folded.as_deref(), scale);
                let laid = kit::label(labels, fonts, Face::Caption, text.as_str(), scale);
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
            let theme = (&theme, &mut *icons, lit == Some(index));
            margin(canvas, painter, &at, (editor, decor), theme, scale);
        }
        let docs = Arc::clone(&decor.docs);
        self.docs(canvas, scale, (editor, &docs), &shown, (gutter, shift));
        for (rect, target) in spots {
            self.hit(canvas, rect, target, kit::Role::Button);
        }
    }

    /// Левый край текста в редакторе `editor`.
    pub fn gutter(&mut self, editor: &Editor, scale: f32) -> f32 {
        gutter_width(digits(editor), scale, self.cell_width(scale))
    }

    /// Левый край текста, при котором разложены строки.
    pub(in crate::paint) fn laid_gutter(&self) -> f32 {
        let (_, scale, digits, cell) = self.rows_for;

        gutter_width(digits, scale, cell)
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
    pub(in crate::paint) fn row(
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
        (editor, decor): (&Editor, &Decor),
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
            (editor, &Decor::default()),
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
                    (&editor, &Decor::default()),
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
                    (Some(editor), &Decor::default(), None, None),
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
            (Some(&editor), &Decor::default(), None, None),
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
            (Some(&editor), &Decor::default(), None, None),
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
            (Some(&editor), &Decor::default(), None, None),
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
                (&editor, &Decor::default()),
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
            (Some(&editor), &Decor::default(), None, None),
            true,
        );
        assert_eq!(line(&painter, &editor), Some(4));

        editor.apply(Command::Scroll(7.0));
        assert_eq!(line(&painter, &editor), None);
        painter.pane(
            &mut whole(&mut pixels, WIDTH),
            1.0,
            (Some(&editor), &Decor::default(), None, None),
            true,
        );
        assert_eq!(line(&painter, &editor), Some(11));
    }

    #[test]
    fn edited_line_is_repainted() {
        let mut editor = editor("edited", "было\nвторая");
        let mut painter = Painter::new();
        let frame = |painter: &mut Painter, editor: &Editor| {
            render(painter, (editor, &Decor::default()), (WIDTH, 4, 1.0), false)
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
            render(painter, (editor, &Decor::default()), (WIDTH, 4, 1.0), false)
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
                render(painter, (&editor, &Decor::default()), (WIDTH, 6, 1.0), true)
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
            render(painter, (editor, &Decor::default()), (WIDTH, 4, 1.0), true)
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
                (Some(editor), &Decor::default(), None, None),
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
                (Some(editor), &Decor::default(), None, None),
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
            (Some(&editor), &Decor::default(), None, None),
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
            (Some(&editor), &Decor::default(), None, None),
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
        let decor = Decor {
            foldable: Arc::new(vec![(0, 2)]),
            ups: Arc::new(vec![1]),
            ..Decor::default()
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
            (Some(&editor), &Decor::default(), None, None),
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
            (Some(&editor), &Decor::default(), None, None),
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
                (Some(&editor), &Decor::default(), None, None),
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
            (Some(&editor), &Decor::default(), None, None),
            true,
        );

        assert!(pixels.iter().all(|&pixel| pixel != 0));
    }

    #[test]
    fn search_matches_are_highlighted_under_the_text() {
        let editor = editor("marks", "раз два\nтри\n");
        let mut painter = Painter::new();
        let frame = |painter: &mut Painter, decor: &Decor| {
            render(painter, (&editor, decor), (WIDTH, 4, 1.0), false)
        };
        let plain = frame(&mut painter, &Decor::default());
        let decor = Decor {
            marks: Arc::new(vec![(0, 4, 7), (1, 0, 3)]),
            ..Decor::default()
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
        let frame = |painter: &mut Painter, editor: &Editor, decor: &Decor| {
            render(painter, (editor, decor), (WIDTH, 3, 1.0), false)
        };
        // Свой цвет слова: у Графита цвет ключевого слова совпадает с цветом строки статуса.
        let keyword = 0x00ff00;
        let mut theme = Theme::DARK;
        theme.syntax[0] = keyword;
        painter.set_theme(theme);
        assert!(!frame(&mut painter, &editor, &Decor::default()).contains(&keyword));

        // Слово `fn` стоит после 60 двухбайтовых букв: байты 120..122.
        let decor = Decor {
            tints: Some(Arc::new(vec![
                [(120, 122, Class::Keyword)].into(),
                Arc::new([]),
            ])),
            ..Decor::default()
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
        let frame = |painter: &mut Painter, decor: &Decor| {
            render(painter, (&editor, decor), (WIDTH, 4, 1.0), false)
        };
        let plain = frame(&mut painter, &Decor::default());
        let decor = Decor {
            note: Some((1, "подпись".into())),
            ..Decor::default()
        };
        let noted = frame(&mut painter, &decor);

        // Первая строка и начало второй не изменились, правее текста второй появилась подпись.
        assert_eq!(area(&plain, 0, 0..WIDTH), area(&noted, 0, 0..WIDTH));
        assert_eq!(area(&plain, 1, 0..90), area(&noted, 1, 0..90));
        assert_ne!(area(&plain, 1, 90..WIDTH), area(&noted, 1, 90..WIDTH));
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
            let decor = Decor {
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
                ..Decor::default()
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
        use crate::paint::{Decor, Painter, Target, tests};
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
