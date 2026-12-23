//! Подсказки в коде: раздвигают разложенную строку и сдвигают ячейки символов, которые стоят после
//! них.

use pepe_core::{Editor, Inlay, TextPosition, cells::column_at_cell};

use crate::draw::fonts::glyphs::LaidOutLine;

/// Поле вокруг подписи подсказки на её фоне.
pub const INLAY_PAD: f32 = 3.0;
/// Зазор между фоном подсказки и соседним текстом с каждой стороны.
pub const INLAY_MARGIN: f32 = 1.5;

/// Подсказки строки `index` перед символами от `from` до `to`.
pub fn inlays_between(editor: &Editor, index: usize, from: usize, to: usize) -> &[Inlay] {
    let inlays = editor.inlays(index);
    let start = inlays.partition_point(|inlay| inlay.at.column < from);

    &inlays[start..start + inlays[start..].partition_point(|inlay| inlay.at.column < to)]
}

/// Раздвигает часть строки `line`, разложенную с символа `from` (её текст - `text`), под подсказки
/// `inlays`: символ после подсказки и всё правее сдвигается на её ширину.
pub(crate) fn shift_for_inlays(
    line: &mut LaidOutLine,
    text: &str,
    from: usize,
    inlays: &[Inlay],
    cell: f32,
) {
    for inlay in inlays {
        let column = inlay.at.column - from;
        let inlay_width = inlay.cells() as f32 * cell;
        let byte = (text.char_indices().nth(column)).map_or(text.len(), |(byte, _)| byte);
        line.char_edges
            .iter_mut()
            .skip(column)
            .for_each(|edge| *edge += inlay_width);
        (line.glyphs.iter_mut())
            .filter(|glyph| glyph.start >= byte)
            .for_each(|glyph| glyph.x += inlay_width);
        line.width += inlay_width;
    }
}

/// Как `column_at_cell`, но в строке `index` редактора с её подсказками. Ячейки подсказки относятся
/// к символу, перед которым она стоит.
pub fn seek_line(editor: &Editor, index: usize, cell: usize) -> (usize, usize) {
    let (inlays, tab_width) = (editor.inlays(index), editor.indentation().tab_width);
    let chunks = editor.buffer().line_chunks(index);
    if inlays.is_empty() {
        return column_at_cell(chunks, cell, tab_width);
    }
    let line = editor.buffer().line(index, 0..usize::MAX);
    let (mut end, mut inlay_cells) = ((0, 0), 0);
    let mut remaining = inlays.iter().peekable();
    for grapheme in pepe_core::cells::graphemes(&line, 0, tab_width) {
        if end.1 + inlay_cells >= cell {
            break;
        }
        while let Some(inlay) = remaining.next_if(|inlay| inlay.at.column <= end.0) {
            inlay_cells += inlay.cells();
        }
        end = (grapheme.next(), grapheme.end);
    }

    (end.0, end.1 + inlay_cells)
}

/// Сколько ячеек занимают подсказки в строке курсора `position` до него. Подсказка перед символом
/// курсора тоже считается: курсор стоит после неё.
pub fn cells_before(editor: &Editor, position: TextPosition) -> usize {
    let preceding = (editor.inlays(position.line).iter()).take_while(|inlay| inlay.at <= position);

    preceding.map(Inlay::cells).sum()
}
