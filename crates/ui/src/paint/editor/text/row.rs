//! Раскладка строки текста: токены, фон выделения и найденного, подчёркивания, плашка свёрнутого.

use super::{MergedColors, VisibleRow, inlay};
use crate::paint::*;
use crate::text::Phrase;

/// Раскладывает строку `index`, если разложенное окно не показывает ячеек `cells` в её
/// нынешнем виде. При сдвиге окно раскладывается с запасом по краям, чтобы следующий сдвиг его
/// не раскладывал заново, и с ячейки, кратной ширине таба: от неё шейпер считает позиции табов
/// так же, как от начала строки.
pub(in crate::paint) fn lay_row(
    rows: &mut HashMap<(usize, usize), Row>,
    fonts: &mut FontSystem,
    editor: &Editor,
    index: usize,
    (start, end): (usize, usize),
    (scale, cell): (f32, f32),
) {
    if rows
        .get(&(index, 0))
        .is_some_and(|row| row.shows(editor, index, start, end))
    {
        return;
    }
    let buffer = editor.buffer();
    let margin = if start == 0 { 0 } else { (end - start) / 4 };
    let aligned = start.saturating_sub(margin) / TAB_WIDTH as usize * TAB_WIDTH as usize;
    let (from, from_cell) = inlay::seek_line(editor, index, aligned);
    let limit = end + margin - from_cell.min(end);
    let source = buffer.line(index, from..from + limit).into_owned();
    let number = shape(fonts, &(index + 1).to_string(), scale);
    let mut text = shape(fonts, &source, scale);
    let inlays = inlay::within(editor, index, from, from + limit).to_vec();
    inlay::place(&mut text, &source, from, &inlays, cell);
    let row = Row {
        number,
        cells: (text.width / cell).round() as usize,
        text,
        revision: buffer.revision(),
        painted: None,
        source,
        from,
        limit,
        from_cell,
        inlays,
    };
    rows.insert((index, 0), row);
}

/// Раскладывает ряд перенесённой строки `index` - символы от `from` до `to`, если он разложен
/// не таким. Ряд раскладывается целиком и сам по себе: табы в нём отсчитаны от его начала.
pub(in crate::paint) fn lay_piece(
    rows: &mut HashMap<(usize, usize), Row>,
    fonts: &mut FontSystem,
    editor: &Editor,
    (index, from, to): (usize, usize, usize),
    (scale, cell): (f32, f32),
) {
    let buffer = editor.buffer();
    let inlays = inlay::within(editor, index, from, to);
    let fresh = |row: &Row| {
        (row.from, row.limit, row.from_cell) == (from, to - from, 0)
            && row.inlays == inlays
            && buffer.line_is(index, from..to, &row.source)
    };
    if rows.get(&(index, from)).is_some_and(fresh) {
        return;
    }
    let source = buffer.line(index, from..to).into_owned();
    let number = match from {
        0 => shape(fonts, &(index + 1).to_string(), scale),
        _ => shape(fonts, "", scale),
    };
    let mut text = shape(fonts, &source, scale);
    inlay::place(&mut text, &source, from, inlays, cell);
    let row = Row {
        number,
        cells: (text.width / cell).round() as usize,
        text,
        revision: buffer.revision(),
        painted: None,
        source,
        from,
        limit: to - from,
        from_cell: 0,
        inlays: inlays.to_vec(),
    };
    rows.insert((index, from), row);
}

/// Кладёт в окно `row` строки `index` её участки `tints` с токенами `tokens` поверх, если там
/// сложены не они: в кадре наложение считается только после смены текста, цветов или токенов.
pub(super) fn paint_tokens(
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
    row.painted = Some(MergedColors {
        revision,
        tints: Arc::clone(tints),
        tokens: Arc::clone(tokens),
        spans,
    });
}

/// Фоны строки под текстом: изменённая строка, плашка свёрнутого (под указателем, `lit`, -
/// ярче), вхождения поиска, слово-ссылка, выделения курсоров `selected` (начало и конец).
pub(in crate::paint) fn backgrounds(
    canvas: &mut Canvas,
    at: &VisibleRow,
    (editor, decor, selected): (&Editor, &TextDecorations, &[(Cursor, Cursor)]),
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
    if let Some(more) = folded_more(editor, index).filter(|_| at.last) {
        let (left, right) = fold_badge_span(at, &more, scale);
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
    // Выделение в строке: от символа `low` до `high`, `usize::MAX` - с переводом строки. Ряд
    // перенесённой строки показывает его часть, задевающую символы ряда.
    let (start, end) = match at.last {
        true => (at.row.from, usize::MAX),
        false => (at.row.from, at.row.from + at.row.limit),
    };
    for &(from, to) in selected {
        if !(from.line..=to.line).contains(&index) {
            continue;
        }
        let low = if from.line == index { from.column } else { 0 };
        let high = if to.line == index {
            to.column
        } else {
            usize::MAX
        };
        if low >= end || high <= start {
            continue;
        }
        // Отступ ряда продолжения не выделяется.
        let left = match low > start || !at.first {
            true => at.stop(low),
            false => at.gutter,
        };
        // Выделенный перевод строки показан ещё одной ячейкой.
        let right = match (high, at.last) {
            (usize::MAX, true) => at.stop(usize::MAX) + at.cell,
            (high, _) => at.stop(high),
        };
        canvas.fill(left, right, top, height, theme.selection);
    }
}

/// Волны замечаний под строкой; конец за пределом строки - до её конца.
pub(in crate::paint) fn underlines(
    canvas: &mut Canvas,
    at: &VisibleRow,
    problems: &[(usize, usize, usize, bool)],
    theme: &Theme,
    scale: f32,
) {
    let found = &problems[problems.partition_point(|&(line, ..)| line < at.index)..];
    let here = found.iter().take_while(|place| place.0 == at.index);
    for &(_, from, to, error) in here.filter(|place| at.meets(place.1, place.2)) {
        let color = if error { theme.error } else { theme.warning };
        let right = at
            .stop(to)
            .min(at.stop(usize::MAX))
            .max(at.stop(from) + at.cell);
        let bottom = at.top + at.height as i32;
        squiggle(canvas, at.stop(from), right, bottom, scale, color);
    }
}

/// Подпись о скрытых строках свёрнутой строки, если строка `index` свёрнута.
/// Поле плашки свёрнутого вокруг текста строки и подписи о скрытых строках.
const PLATE_PAD: f32 = 4.0;

/// Левый и правый край плашки свёрнутой строки `at` с подписью `more`: от начала текста
/// строки до конца подписи. По ним и рисуется плашка, и ищется щелчок по ней.
pub(in crate::paint) fn fold_badge_span(at: &VisibleRow, more: &str, scale: f32) -> (f32, f32) {
    let indent = (at.row.source.chars())
        .take_while(|sign| sign.is_whitespace())
        .count();
    let left = at.stop(at.row.from + indent) - PLATE_PAD * scale;

    (
        left,
        fold_badge_right(at.stop(usize::MAX), at.cell, more, scale),
    )
}

/// Правый край плашки свёрнутой строки, текст которой кончается в `end`, с подписью `more`
/// через ячейку `cell` после него.
pub(super) fn fold_badge_right(end: f32, cell: f32, more: &str, scale: f32) -> f32 {
    end + cell * (1 + more.chars().count()) as f32 + PLATE_PAD * scale
}

/// Левый край подписи строки, текст которой кончается в `end`: после плашки свёрнутого с
/// подписью `folded`, если строка свёрнута.
pub(super) fn note_left(end: f32, cell: f32, folded: Option<&str>, scale: f32) -> f32 {
    let end = folded.map_or(end, |more| fold_badge_right(end, cell, more, scale));

    end + NOTE_GAP * cell
}

impl Painter {
    /// Подпись `text` строки `line` в конце её ряда с верхом `top`: от `left` до `right`,
    /// длинная укорочена многоточием, при месте меньше `NOTE_MIN` символов не рисуется. Под
    /// указателем вся подпись - подсказкой.
    pub(super) fn row_note(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        ((left, top), right): ((f32, i32), f32),
        (line, text): (usize, &str),
    ) {
        let room = right - left;
        if room < NOTE_MIN * self.cell_width(scale) {
            return;
        }
        let fitted = self.fit(Face::Caption, text, room, scale);
        let height = line_height(scale);
        let at = (left, Face::Caption.centered(top, height, scale));
        let dim = self.theme.dim;
        let width = self.write(canvas, scale, Face::Caption, &*fitted, at, dim);
        let rect = Rect {
            left,
            top,
            width,
            height,
        };
        let tip = Tip::Text(text.into());
        self.hit_tip(canvas, rect, Target::Note(line), kit::Role::Glance, tip);
    }
}

pub(in crate::paint) fn folded_more(editor: &Editor, index: usize) -> Option<String> {
    let at = (editor.folds())
        .binary_search_by_key(&index, |fold| fold.head)
        .ok()?;
    let hidden = editor.folds()[at].last - index;

    Some(Phrase::FoldedLines(hidden).to_string())
}

#[cfg(test)]
mod tests {

    #[test]
    fn note_of_a_folded_line_stands_after_its_plate() {
        let (end, cell) = (100.0, 8.0);
        let plate = super::fold_badge_right(end, cell, "… 28 строк", 1.0);
        assert!(super::note_left(end, cell, Some("… 28 строк"), 1.0) > plate);
        assert_eq!(
            super::note_left(end, cell, None, 1.0),
            end + super::NOTE_GAP * cell
        );
    }
}
