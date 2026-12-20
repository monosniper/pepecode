//! Текст редактора: видимые строки и геометрия попадания указателя в текст и в знаки;
//! раскладка строки с фоном и подчёркиваниями - `row`, колонка номеров с её знаками - `gutter`,
//! подсказки в коде - `inlay`.

use crate::draw::base::*;

mod grid;
pub(crate) mod gutter;
pub(crate) mod inlay;
pub(crate) mod row;

pub use gutter::MethodSign;
pub(crate) use gutter::{digits, gutter_width};

pub(crate) use pepe_core::cells::seek;

/// Ячейка строки, в которой стоит курсор.
pub fn cursor_column(editor: &Editor) -> f64 {
    let cursor = editor.cursor();

    (editor.cell_column(cursor) + inlay::cells_before(editor, cursor)) as f64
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
pub fn sign_start(stops: &[f32], column: usize) -> usize {
    let at = stops.get(column).copied().unwrap_or(f32::INFINITY);

    stops[..column.min(stops.len())].partition_point(|&stop| stop < at)
}

#[cfg(test)]
mod wide_tests;

#[cfg(test)]
pub(crate) mod tests {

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
