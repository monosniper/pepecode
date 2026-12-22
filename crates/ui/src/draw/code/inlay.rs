//! Подсказки в коде: место под них в разложенной строке, подписи на фоне и щелчок по ним.

use pepe_core::{Editor, Inlay, TextPosition, cells::column_at_cell};

use crate::draw::fonts::glyphs::LaidOutLine;

/// Поле вокруг подписи подсказки на её фоне.
pub const INLAY_PAD: f32 = 3.0;
/// Зазор между фоном подсказки и соседним текстом с каждой стороны.
pub const INLAY_MARGIN: f32 = 1.5;
/// Подсказки строки `index` перед символами от `from` до `to`.
pub fn inlays_between(editor: &Editor, index: usize, from: usize, to: usize) -> &[Inlay] {
    let all = editor.inlays(index);
    let start = all.partition_point(|inlay| inlay.at.column < from);

    &all[start..start + all[start..].partition_point(|inlay| inlay.at.column < to)]
}

/// Раздвигает окно `laid` строки с символа `from` (текст окна - `source`) под подсказки
/// `inlays`: символ после подсказки и всё правее встают дальше на её ширину.
pub(crate) fn shift_for_inlays(
    laid: &mut LaidOutLine,
    source: &str,
    from: usize,
    inlays: &[Inlay],
    cell: f32,
) {
    for inlay in inlays {
        let column = inlay.at.column - from;
        let gap = inlay.cells() as f32 * cell;
        let byte = (source.char_indices().nth(column)).map_or(source.len(), |(byte, _)| byte);
        laid.char_edges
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
        return column_at_cell(chunks, cell);
    }
    let line = editor.buffer().line(index, 0..usize::MAX);
    let (mut at, mut extra) = ((0, 0), 0);
    let mut next = inlays.iter().peekable();
    for sign in pepe_core::cells::graphemes(&line, 0) {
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

/// Ячеек под подсказками строки курсора `position` до него: курсор стоит после подсказки своего
/// символа.
pub fn cells_before(editor: &Editor, position: TextPosition) -> usize {
    let before = (editor.inlays(position.line).iter()).take_while(|inlay| inlay.at <= position);

    before.map(Inlay::cells).sum()
}
