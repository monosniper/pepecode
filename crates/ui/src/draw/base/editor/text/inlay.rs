//! Подсказки в коде: место под них в разложенной строке, плашки с подписью и щелчок по ним.

use pepe_core::Inlay;

use super::{Row, VisibleRow, seek};
use crate::draw::base::*;

/// Поле подписи подсказки внутри плашки.
pub const INLAY_PAD: f32 = 3.0;
/// Зазор между плашкой и соседним текстом с каждой стороны.
pub const INLAY_MARGIN: f32 = 1.5;
/// Подсказки строки `index` перед символами от `from` до `to`.
pub fn within(editor: &Editor, index: usize, from: usize, to: usize) -> &[Inlay] {
    let all = editor.inlays(index);
    let start = all.partition_point(|inlay| inlay.at.column < from);

    &all[start..start + all[start..].partition_point(|inlay| inlay.at.column < to)]
}

/// Раздвигает окно `laid` строки с символа `from` (текст окна - `source`) под подсказки
/// `inlays`: символ после подсказки и всё правее встают дальше на её ширину.
pub(crate) fn place(
    laid: &mut LaidOutLines,
    source: &str,
    from: usize,
    inlays: &[Inlay],
    cell: f32,
) {
    for inlay in inlays {
        let column = inlay.at.column - from;
        let gap = inlay.cells() as f32 * cell;
        let byte = (source.char_indices().nth(column)).map_or(source.len(), |(byte, _)| byte);
        laid.stops
            .iter_mut()
            .skip(column)
            .for_each(|stop| *stop += gap);
        (laid.glyphs.iter_mut())
            .filter(|glyph| glyph.start >= byte)
            .for_each(|glyph| glyph.x += gap);
        laid.width += gap;
    }
}

/// `seek` по строке `index` редактора с её подсказками: подсказка стоит в начале места своего
/// символа.
pub fn seek_line(editor: &Editor, index: usize, cell: usize) -> (usize, usize) {
    let inlays = editor.inlays(index);
    let chunks = editor.buffer().line_chunks(index);
    if inlays.is_empty() {
        return seek(chunks, cell);
    }
    let line = editor.buffer().line(index, 0..usize::MAX);
    let (mut at, mut extra) = ((0, 0), 0);
    let mut next = inlays.iter().peekable();
    for sign in pepe_core::cells::walk(&line, 0) {
        if at.1 + extra >= cell {
            break;
        }
        while let Some(inlay) = next.next_if(|inlay| inlay.at.column <= at.0) {
            extra += inlay.cells();
        }
        at = (sign.next(), sign.end);
    }

    (at.0, at.1 + extra)
}

/// Ячеек под подсказками строки курсора `cursor` до него: курсор стоит после подсказки своего
/// символа.
pub fn cells_before(editor: &Editor, cursor: Cursor) -> usize {
    let before = (editor.inlays(cursor.line).iter()).take_while(|inlay| inlay.at <= cursor);

    before.map(Inlay::cells).sum()
}

/// Символ, на месте подсказки которого в окне `row` стоит точка `x` (от начала окна).
pub(crate) fn under(row: &Row, x: f32, cell: f32) -> Option<usize> {
    row.inlays.iter().find_map(|inlay| {
        let right = *row.text.stops.get(inlay.at.column - row.from)?;
        let left = right - inlay.cells() as f32 * cell;

        (left..right).contains(&x).then_some(inlay.at.column)
    })
}

/// Плашки подсказок ряда `at` с подписью приглушённым цветом, посередине своего места.
pub(crate) fn draw_inlays(
    canvas: &mut Canvas,
    (fonts, glyphs, labels): (&mut FontSystem, &mut SwashCache, &mut kit::Labels),
    at: &VisibleRow,
    theme: &Theme,
    scale: f32,
) {
    let plate = blend(theme.background, theme.text, FILL_SELECTED);
    let inset = size(2.0, scale);
    let top = Face::Inlay.centered(at.top, at.height, scale);
    for inlay in &at.row.inlays {
        let right = at.stop(inlay.at.column);
        let room = inlay.cells() as f32 * at.cell;
        let laid = kit::label(labels, fonts, Face::Inlay, &*inlay.label, scale);
        let pad = INLAY_PAD * scale;
        // Плашка занимает всё своё место, кроме зазоров; подпись - посередине плашки.
        let margin = INLAY_MARGIN * scale;
        let width = (room - 2.0 * margin).max(laid.width + 2.0 * pad).min(room);
        let left = (right - room + (room - width) / 2.0).round();
        let text = left + ((width - laid.width) / 2.0).max(0.0);
        let height = at.height - 2 * inset;
        canvas.round(
            (left, left + width),
            at.top + inset as i32,
            height,
            pad,
            plate,
        );
        draw(canvas, fonts, glyphs, laid, text, top, theme.dim);
    }
}
