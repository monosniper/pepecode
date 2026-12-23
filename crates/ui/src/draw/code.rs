//! Текст редактора: ширина колонок и отступов, видимые строки, место курсора и символа в строке.
//! Строку с фоном и подчёркиваниями раскладывает `row`, колонку номеров со значками - `gutter`,
//! подсказки в коде - `inlay`, а оформление текста описывает `decorations`.

pub(crate) mod decorations;
pub(crate) mod gutter;
pub(crate) mod inlay;
pub(crate) mod row;

pub use crate::draw::{
    FILL_ACTIVE, FILL_HOVER, FILL_SELECTED,
    code::{
        gutter::{FOLD, GIT, MARK, NUMBER_PAD, TEXT_PAD, digits, gutter_width},
        inlay::{INLAY_MARGIN, INLAY_PAD, inlays_between, seek_line},
        row::{FOLD_BADGE_PAD, fold_badge_right, folded_lines_label, note_left},
    },
};

use pepe_core::{Editor, TextPosition, bidi::caret_cell};

pub const CARET_WIDTH: f32 = 2.0;

/// Отступ подписи строки от её конца, в символах.
const NOTE_GAP: f32 = 4.0;
/// Если места меньше, чем на столько символов, подпись строки не рисуется.
pub const NOTE_MIN: f32 = 12.0;

/// Ячейка строки, в которой стоит курсор, вместе с подсказками перед ним.
pub fn caret_column(editor: &Editor) -> f64 {
    position_column(editor, editor.caret_position())
}

/// Ячейка строки, в которой стоял бы курсор перед местом `position`, вместе с подсказками перед ним.
pub fn position_column(editor: &Editor, position: TextPosition) -> f64 {
    let cell = match editor.line_direction(position.line) {
        Some(direction) => {
            let line = editor.buffer().line(position.line, 0..usize::MAX);
            let tab_width = editor.indentation().tab_width;

            caret_cell(&line, position.column, tab_width, direction)
        }
        None => editor.cell_column(position),
    };

    (cell + inlay::cells_before(editor, position)) as f64
}

/// Первая видимая строка списка, верх которого - `top` (в строках высотой `line` пикселей, возможно
/// дробный), и сколько её пикселей скрыто за верхним краем.
pub fn rows_from(top: f64, line: usize) -> (usize, usize) {
    let offset = (top * line as f64).round() as usize;

    (offset / line, offset % line)
}

/// Первая и последняя строка свёртки, которая начинается со строки `line`.
pub fn folded_span(editor: &Editor, line: usize) -> Option<(usize, usize)> {
    let folds = editor.folds();
    let index = folds.binary_search_by_key(&line, |fold| fold.head).ok()?;

    Some((folds[index].head, folds[index].last))
}

#[cfg(test)]
pub(crate) mod tests {

    use pepe_core::{TAB_WIDTH, cells::column_at_cell};

    #[test]
    fn seek_finds_the_character_at_a_cell() {
        let chars = || ["ab\tcd\t\te"].into_iter();

        assert_eq!(column_at_cell(chars(), 0, TAB_WIDTH), (0, 0));
        assert_eq!(column_at_cell(chars(), 2, TAB_WIDTH), (2, 2));
        // Ячейки 2-3 занимает таб, поэтому первый символ не левее ячейки 3 начинается в ячейке 4.
        assert_eq!(column_at_cell(chars(), 3, TAB_WIDTH), (3, 4));
        assert_eq!(column_at_cell(chars(), 8, TAB_WIDTH), (6, 8));
        assert_eq!(column_at_cell(chars(), 12, TAB_WIDTH), (7, 12));
        // За концом строки - число символов и ячейка за последним.
        assert_eq!(column_at_cell(chars(), 99, TAB_WIDTH), (8, 13));
        // Куски без табов проходятся целиком и останавливаются на искомой ячейке.
        let chunks = || ["abc", "d\te", "fgh"].into_iter();
        assert_eq!(column_at_cell(chunks(), 2, TAB_WIDTH), (2, 2));
        assert_eq!(column_at_cell(chunks(), 5, TAB_WIDTH), (5, 8));
        assert_eq!(column_at_cell(chunks(), 9, TAB_WIDTH), (6, 9));
        assert_eq!(column_at_cell(chunks(), 99, TAB_WIDTH), (9, 12));
    }
}
