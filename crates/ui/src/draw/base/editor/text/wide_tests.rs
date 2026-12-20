//! Проверки широких знаков в тексте редактора: курсор, выделение и щелчок по ячейкам графем.

use pepe_core::{Command, Cursor, Editor};

use crate::draw::base::drawn::{self, Kind};
use crate::draw::base::tests::{editor, whole};
use crate::draw::base::{Painter, TextDecorations, line_height};
use crate::theme::Theme;

const WIDTH: usize = 400;

/// Высота кадра в три строки.
fn height() -> usize {
    line_height(1.0) * 3
}

/// Кадр редактора и список нарисованного в нём, левый край текста и ширина ячейки.
fn frame(painter: &mut Painter, editor: &Editor) -> (Vec<drawn::Drawn>, f32, f32) {
    let mut pixels = vec![0; WIDTH * height()];
    painter.begin();
    let decor = TextDecorations::default();
    let canvas = &mut whole(&mut pixels, WIDTH);
    painter.pane(canvas, 1.0, (Some(editor), &decor, None, None), true);

    (
        drawn::list(),
        painter.laid_gutter(),
        painter.cell_width(1.0),
    )
}

fn near(value: f32, expected: f32) -> bool {
    (value - expected).abs() <= 1.0
}

#[test]
fn caret_and_selection_stand_on_the_cells_of_wide_signs() {
    let mut painter = Painter::new();
    // Ячейки: "a" 0, "漢" 1-2, "🙂" 3-4, "b" 5.
    let mut editor = editor("wide.txt", "a漢🙂b\n");
    for (column, select) in [(1, false), (3, true)] {
        let cursor = Cursor { line: 0, column };
        editor.apply(Command::Place { cursor, select });
    }
    let (list, left, cell) = frame(&mut painter, &editor);
    let theme = Theme::DARK;
    let rect = |color| (list.iter()).find(|drawn| drawn.kind == Kind::Rect && drawn.color == color);
    let caret = rect(theme.cursor).expect("курсор");
    assert!(near(caret.place.left, left + 5.0 * cell), "{caret:?}");
    let selection = rect(theme.selection).expect("выделение");
    assert!(near(selection.place.left, left + cell), "{selection:?}");
    assert!(
        near(selection.place.right, left + 5.0 * cell),
        "{selection:?}"
    );
}

#[test]
fn click_on_a_half_of_a_wide_sign_lands_on_its_nearer_edge() {
    let mut painter = Painter::new();
    // Ячейки: "a" 0, "漢" 1-2, "👍🏽" из двух символов 3-4, "b" 5.
    let editor = editor("halves.txt", "a漢👍\u{1f3fd}b\n");
    let (_, left, cell) = frame(&mut painter, &editor);
    let (y, height) = (line_height(1.0) as f64 / 2.0, height());
    let x = |cells: f32| f64::from(left + cells * cell);
    let at = |cells| (painter.locate(x(cells), y, height, 1.0, &editor)).map(|it| it.column);
    assert_eq!(at(1.4), Some(1));
    assert_eq!(at(2.6), Some(2));
    // Ближе к началу эмодзи - его начало, а не символ внутри него.
    assert_eq!(at(3.4), Some(2));
    assert_eq!(at(4.6), Some(4));
    // Знак под точкой - сам знак и на его второй половине.
    let under = |cells| (painter.cell(x(cells), y, height, 1.0, &editor)).map(|it| it.column);
    assert_eq!(under(2.5), Some(1));
    assert_eq!(under(4.5), Some(2));
}
