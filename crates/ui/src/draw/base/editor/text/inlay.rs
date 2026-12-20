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

#[cfg(test)]
mod tests {
    use pepe_core::Command;

    use super::*;
    use crate::draw::base::drawn::{self, Kind};
    use crate::draw::base::tests::{editor, whole};

    const WIDTH: usize = 400;
    const ROW: usize = 20;

    fn inlay(line: usize, column: usize, label: &str) -> Inlay {
        Inlay {
            at: Cursor { line, column },
            label: label.into(),
        }
    }

    /// Кадр в пять рядов и список нарисованного в нём.
    fn frame(painter: &mut Painter, editor: &Editor) -> Vec<drawn::Drawn> {
        let mut pixels = vec![0; WIDTH * ROW * 5];
        painter.begin();
        let decor = TextDecorations::default();
        let canvas = &mut whole(&mut pixels, WIDTH);
        painter.pane(canvas, 1.0, (Some(editor), &decor, None, None), true);

        drawn::list()
    }

    fn carets(list: &[drawn::Drawn], gutter: f32) -> Vec<drawn::Place> {
        (list.iter())
            .filter(|drawn| drawn.kind == Kind::Rect && drawn.color == Theme::DARK.cursor)
            .map(|drawn| drawn.place)
            .filter(|place| place.left >= gutter)
            .collect()
    }

    #[test]
    fn inlay_is_drawn_at_its_argument_and_the_caret_stands_after_it() {
        let mut painter = Painter::new();
        let mut editor = editor("inlay-drawn", "f(a, b)\n");
        editor.apply(Command::Inlays(vec![inlay(0, 2, "x:"), inlay(0, 5, "y:")]));
        editor.apply(Command::Place {
            cursor: Cursor { line: 0, column: 2 },
            select: false,
        });
        let list = frame(&mut painter, &editor);
        let (cell, gutter) = (painter.cell_width(1.0), painter.gutter(&editor, 1.0));
        let near = |drawn: f32, at: f32| (drawn - at).abs() < 1.0;
        // "x:" - на трёх ячейках после "f(", приглушённым цветом и мельче кода.
        let label = drawn::text(&list, "x:").expect("подсказка x:");
        assert_eq!(label.color, Theme::DARK.dim);
        assert!(label.place.left > gutter + 2.0 * cell);
        assert!(label.place.right < gutter + 5.0 * cell);
        let line = drawn::text(&list, "f(a, b)").expect("строка");
        assert!(near(line.place.left, gutter));
        assert!(
            near(line.place.width(), 13.0 * cell),
            "строка раздвинута на подсказки"
        );
        // Курсор у "a" - после подсказки, перед своим символом.
        let caret = carets(&list, gutter);
        assert_eq!(caret.len(), 1);
        assert!(near(caret[0].left, gutter + 5.0 * cell));
        // Щелчок по подсказке - к символу после неё, по "a" - как без неё.
        let at = |x: f32| {
            let found = painter.locate(f64::from(x), 10.0, ROW * 5, 1.0, &editor);

            found.map(|cursor| cursor.column)
        };
        assert_eq!(at(gutter + 2.5 * cell), Some(2));
        assert_eq!(at(gutter + 4.5 * cell), Some(2));
        assert_eq!(at(gutter + 5.8 * cell), Some(3));
        assert_eq!(at(gutter + 1.2 * cell), Some(1));
        assert_eq!(cursor_column(&editor), 5.0);
        // Выключенные подсказки - строка как есть.
        editor.apply(Command::Inlays(Vec::new()));
        let list = frame(&mut painter, &editor);
        assert!(drawn::text(&list, "x:").is_none());
        let line = drawn::text(&list, "f(a, b)").expect("строка");
        assert!(near(line.place.width(), 7.0 * cell));
        assert!(near(carets(&list, gutter)[0].left, gutter + 2.0 * cell));
    }

    #[test]
    fn inlay_at_a_wrap_starts_the_continuation_row() {
        let mut painter = Painter::new();
        let mut editor = editor("inlay-wrap-row", &"слово ".repeat(30));
        let columns = painter.text_columns(WIDTH, 1.0, &editor) as usize - 1;
        editor.apply(Command::Wrap(columns));
        let first = editor.breaks(0)[0];
        editor.apply(Command::Inlays(vec![inlay(0, first, "word:")]));
        assert_eq!(
            editor.breaks(0)[0],
            first,
            "подсказка у начала ряда разрыв не двигает"
        );
        editor.apply(Command::Place {
            cursor: Cursor {
                line: 0,
                column: first,
            },
            select: false,
        });
        let list = frame(&mut painter, &editor);
        let (cell, gutter) = (painter.cell_width(1.0), painter.gutter(&editor, 1.0));
        let lead = gutter + editor.continuation_indent(0) as f32 * cell;
        let label = drawn::text(&list, "word:").expect("подсказка");
        assert_eq!(label.place.top as usize / ROW, 1, "во втором ряду");
        assert!(label.place.left >= lead);
        let caret = carets(&list, gutter);
        assert_eq!(caret[0].top as usize, ROW);
        assert!((caret[0].left - (lead + 6.0 * cell)).abs() < 1.0);
    }
}
