//! Текст редактора: колонки, отступы и подписи строки кода, видимые строки и геометрия попадания
//! указателя в текст и в значки; раскладка строки с фоном и подчёркиваниями - `row`, колонка
//! номеров с её значками - `gutter`, подсказки в коде - `inlay`, оформление текста -
//! `decorations`.

pub(crate) mod decorations;
pub(crate) mod gutter;
pub(crate) mod inlay;
pub(crate) mod row;

pub use crate::draw::{
    FILL_ACTIVE, FILL_HOVER, FILL_SELECTED,
    code::{
        gutter::{FOLD, GIT, MARK, NUMBER_PAD, TEXT_PAD, digits, gutter_width},
        inlay::{INLAY_MARGIN, INLAY_PAD, cells_before, inlays_between, seek_line},
        row::{FOLD_BADGE_PAD, fold_badge_right, folded_lines_label, note_left},
    },
};

use pepe_core::Editor;

pub const CARET_WIDTH: f32 = 2.0;

/// Отступ подписи строки от её конца, в символах.
const NOTE_GAP: f32 = 4.0;
/// Меньше стольких символов места - подпись строки не рисуется.
pub const NOTE_MIN: f32 = 12.0;

/// Ячейка строки, в которой стоит курсор.
pub fn caret_column(editor: &Editor) -> f64 {
    let position = editor.caret_position();

    (editor.cell_column(position) + inlay::cells_before(editor, position)) as f64
}

/// Первая видимая строка списка с дробным верхом `top` (в строках высотой `line` пикселей) и
/// её часть в пикселях, ушедшая за верхний край.
pub fn rows_from(top: f64, line: usize) -> (usize, usize) {
    let offset = (top * line as f64).round() as usize;

    (offset / line, offset % line)
}

/// Свёрнутое с первой строкой `line`: первая и последняя строки.
pub fn folded_span(editor: &Editor, line: usize) -> Option<(usize, usize)> {
    let folds = editor.folds();
    let at = folds.binary_search_by_key(&line, |fold| fold.head).ok()?;

    Some((folds[at].head, folds[at].last))
}

/// Первый символ графемы, в которой стоит символ `column`: у символов внутри графемы граница
/// та же, что у её первого.
pub fn grapheme_start(stops: &[f32], column: usize) -> usize {
    let at = stops.get(column).copied().unwrap_or(f32::INFINITY);

    stops[..column.min(stops.len())].partition_point(|&stop| stop < at)
}

#[cfg(test)]
pub(crate) mod tests {

    use pepe_core::cells::column_at_cell;

    #[test]
    fn seek_finds_the_character_at_a_cell() {
        let chars = || ["ab\tcd\t\te"].into_iter();

        assert_eq!(column_at_cell(chars(), 0), (0, 0));
        assert_eq!(column_at_cell(chars(), 2), (2, 2));
        // Ячейки 2-3 занимает таб: ближайший символ не левее третьей начинается в четвёртой.
        assert_eq!(column_at_cell(chars(), 3), (3, 4));
        assert_eq!(column_at_cell(chars(), 8), (6, 8));
        assert_eq!(column_at_cell(chars(), 12), (7, 12));
        // За концом строки: число символов и ячейка за последним.
        assert_eq!(column_at_cell(chars(), 99), (8, 13));
        // Куски без табов проходятся целиком и останавливаются на искомой ячейке.
        let chunks = || ["abc", "d\te", "fgh"].into_iter();
        assert_eq!(column_at_cell(chunks(), 2), (2, 2));
        assert_eq!(column_at_cell(chunks(), 5), (5, 8));
        assert_eq!(column_at_cell(chunks(), 9), (6, 9));
        assert_eq!(column_at_cell(chunks(), 99), (9, 12));
    }
}
