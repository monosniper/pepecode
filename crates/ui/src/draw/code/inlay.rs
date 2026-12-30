//! Подсказки в коде: сдвигают ячейки символов, которые стоят после них.

use pepe_core::{Editor, Inlay, TextPosition};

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

/// Как `cells::column_at_cell`, но в строке `index` редактора с её подсказками. Ячейки подсказки
/// относятся к символу, перед которым она стоит.
pub fn seek_line(editor: &Editor, index: usize, cell: usize) -> (usize, usize) {
    let (inlays, tab_width) = (editor.inlays(index), editor.indentation().tab_width);
    if inlays.is_empty() {
        return editor.buffer().column_at_cell(index, cell, tab_width);
    }
    let line = editor.buffer().line(index, 0..usize::MAX);
    let (mut end, mut inlay_cells) = ((0, 0), 0);
    let mut remaining_inlays = inlays.iter().peekable();
    for grapheme in pepe_core::cells::graphemes(&line, 0, tab_width) {
        if end.1 + inlay_cells >= cell {
            break;
        }
        while let Some(inlay) = remaining_inlays.next_if(|inlay| inlay.at.column <= end.0) {
            inlay_cells += inlay.cells();
        }
        end = (grapheme.next(), grapheme.end);
    }

    (end.0, end.1 + inlay_cells)
}

/// Сколько ячеек занимают подсказки в строке курсора `position` левее него на экране. Подсказка
/// перед символом курсора тоже считается: курсор стоит после неё.
pub fn cells_before(editor: &Editor, position: TextPosition) -> usize {
    let inlays = editor.inlays(position.line).iter();
    if let Some(order) = editor.line_order(position.line) {
        let gaps = inlays.map(|inlay| (inlay.at.column, inlay.cells()));

        return order.caret_shift(position.column, gaps);
    }
    let preceding_inlays = inlays.take_while(|inlay| inlay.at <= position);

    preceding_inlays.map(Inlay::cells).sum()
}
