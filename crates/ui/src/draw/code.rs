//! Текст редактора: ширина колонок и отступов, видимые строки, место курсора и символа в строке.
//! Строку с фоном и подчёркиваниями раскладывает `row`, колонку номеров со значками - `gutter`,
//! подсказки в коде - `inlay`, а оформление текста описывает `decorations`.

pub(crate) mod decorations;
pub(crate) mod gutter;
pub(crate) mod inlay;
pub mod inline_diff;
pub(crate) mod row;

pub use crate::draw::{
    FILL_ACTIVE, FILL_HOVER, FILL_SELECTED,
    code::{
        gutter::{
            CHANGE_MARK_ALPHA, FOLD, GIT, MARK, NUMBER_PAD, TEXT_PAD, gutter_width, icons_width,
            sign_width,
        },
        inlay::{INLAY_MARGIN, INLAY_PAD, inlays_between, seek_line},
        row::{FOLD_BADGE_PAD, fold_badge_right, folded_lines_label, note_left},
    },
};

use pepe_core::{Editor, TextPosition};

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
    let cell = match editor.line_order(position.line) {
        Some(order) => order.caret_cell(position.column),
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

    use pepe_core::{Buffer, Command, Inlay, TAB_WIDTH, cells::column_at_cell};

    use super::*;

    fn editor(name: &str, text: &str) -> Editor {
        let path = std::env::temp_dir().join(format!("pepe-ui-{name}-{}", std::process::id()));
        std::fs::write(&path, text).unwrap();
        let buffer = Buffer::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        Editor::new(buffer)
    }

    #[test]
    fn caret_column_is_where_the_caret_is_drawn() {
        let mut editor = editor("columns", "a漢b\nab אבג\n");
        let columns = |editor: &Editor, line| -> Vec<f64> {
            let len = editor.buffer().line_len(line);
            let positions = (0..=len).map(|column| TextPosition { line, column });

            positions
                .map(|position| position_column(editor, position))
                .collect()
        };
        assert_eq!(columns(&editor, 0), [0.0, 1.0, 3.0, 4.0]);
        assert_eq!(columns(&editor, 1), [0.0, 1.0, 2.0, 6.0, 5.0, 4.0, 6.0]);
        editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 1, column: 4 },
            select: false,
        });
        assert_eq!(caret_column(&editor), 5.0);
        // Подсказка перед местом сдвигает его.
        let inlay = Inlay {
            at: TextPosition { line: 0, column: 1 },
            label: "x:".into(),
        };
        let cells = inlay.cells() as f64;
        editor.apply(Command::Inlays(vec![inlay]));
        assert_eq!(
            columns(&editor, 0),
            [0.0, 1.0 + cells, 3.0 + cells, 4.0 + cells]
        );
    }

    /// В строке с письмом справа налево подсказка сдвигает то, что стоит на экране правее неё, и
    /// курсор стоит там, где его рисует раздвинутая строка.
    #[test]
    fn caret_column_follows_the_order_on_the_screen() {
        use crate::draw::{Face, Fonts, Scale};

        let fonts = Fonts::new();
        let cell = fonts.cell(Scale::DEFAULT);
        for text in ["ab אבג cd", "אב ab גד", "אבג"] {
            let len = text.chars().count();
            for column in 0..len {
                let mut editor = editor("rtl-inlay", text);
                let inlay = Inlay {
                    at: TextPosition { line: 0, column },
                    label: "x:".into(),
                };
                let gaps = [(column, inlay.cells() as f32 * cell)];
                editor.apply(Command::Inlays(vec![inlay]));
                let line = fonts.spread(&fonts.lay(Face::Code, text, Scale::DEFAULT), &gaps);
                let drawn: Vec<f64> = (line.stops().iter())
                    .map(|stop| f64::from((stop / cell).round()))
                    .collect();
                let counted = (0..=len).map(|column| TextPosition { line: 0, column });
                let counted: Vec<f64> = counted
                    .map(|position| position_column(&editor, position))
                    .collect();
                assert_eq!(counted, drawn, "{text}, подсказка перед {column}");
            }
        }
    }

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
