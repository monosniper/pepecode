use std::{borrow::Cow, collections::HashMap, sync::Arc};

use cosmic_text::{
    Attrs, AttrsList, Family, FontSystem, Hinting, LayoutGlyph, ShapeLine, Shaping, SwashCache,
    Wrap, fontdb,
};
use pepe_core::{Cursor, Editor};

const FONT: &[u8] = include_bytes!("../assets/DejaVuSansMono.ttf");
const FAMILY: &str = "DejaVu Sans Mono";
const FONT_SIZE: f32 = 14.0;
const LINE_HEIGHT: f32 = 22.0;
const TAB_WIDTH: u16 = 4;
const PARAGRAPH_BREAKS: [char; 7] = ['\n', '\r', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2029}'];

const BACKGROUND: u32 = 0x0f1216;
const STATUS_BACKGROUND: u32 = 0x0b0d10;
const TEXT: u32 = 0xc5cbd3;
const DIM: u32 = 0x7d8794;
const CURSOR: u32 = 0xffb454;
const SELECTION: u32 = 0x26374d;
const CURSOR_WIDTH: f32 = 2.0;

pub struct Painter {
    fonts: FontSystem,
    glyphs: SwashCache,
    /// Разложенные номер и текст видимых строк файла по индексу строки.
    rows: HashMap<usize, (Laid, Laid)>,
    /// Ширина кадра, масштаб и версия текста, для которых разложены `rows`.
    rows_for: (usize, f32, u64),
}

struct Laid {
    glyphs: Vec<LayoutGlyph>,
    /// Расстояние от верха строки до базовой линии.
    baseline: f32,
    width: f32,
    /// Левый край каждого символа и правый край последнего, в порядке символов строки.
    stops: Vec<f32>,
}

struct Canvas<'a> {
    pixels: &'a mut [u32],
    width: usize,
}

impl Canvas<'_> {
    /// Закрашивает колонки от `left` до `right` в строке текста с верхом `top` и высотой `height`.
    fn fill(&mut self, left: f32, right: f32, top: i32, height: usize, color: u32) {
        let column = |x: f32| (x.round().max(0.0) as usize).min(self.width);
        for y in top.max(0)..top + height as i32 {
            let row = y as usize * self.width;
            if let Some(pixels) = self.pixels.get_mut(row + column(left)..row + column(right)) {
                pixels.fill(color);
            }
        }
    }
}

impl Painter {
    pub fn new() -> Self {
        let mut db = fontdb::Database::new();
        db.load_font_source(fontdb::Source::Binary(Arc::new(FONT)));

        Self {
            fonts: FontSystem::new_with_locale_and_db("en-US".into(), db),
            glyphs: SwashCache::new(),
            rows: HashMap::new(),
            rows_for: (0, 0.0, 0),
        }
    }

    /// `pixels` - кадр шириной `width` (не ноль) в формате 0x00RRGGBB; `caret` - рисовать ли курсор.
    pub fn paint(
        &mut self,
        pixels: &mut [u32],
        width: usize,
        scale: f32,
        editor: Option<&Editor>,
        caret: bool,
        status: &str,
    ) {
        pixels.fill(BACKGROUND);
        let Some(editor) = editor else {
            return;
        };
        let Self {
            fonts,
            glyphs,
            rows,
            rows_for,
        } = self;
        let buffer = editor.buffer();
        let laid_for = (width, scale, buffer.revision());
        if *rows_for != laid_for {
            rows.clear();
            *rows_for = laid_for;
        }
        let line_height = line_height(scale);
        let status_top = status_top(pixels.len() / width, scale);
        let (first, hidden) = origin(editor, scale);
        let count = (status_top + hidden)
            .div_ceil(line_height)
            .min(buffer.line_count() - first);
        let digits = buffer.line_count().ilog10() as usize + 1;
        let (cursor, selection) = (editor.cursor(), editor.selection());
        let mut canvas = Canvas { pixels, width };
        rows.retain(|index, _| (first..first + count).contains(index));
        for index in first..first + count {
            let top = ((index - first) * line_height) as i32 - hidden as i32;
            let (number, text) = rows.entry(index).or_insert_with(|| {
                let number = format!(" {:>digits$}  ", index + 1);
                let laid = shape(fonts, &number, scale);
                // Шрифт моноширинный: ширина любого символа равна ширине первого символа номера.
                let columns = (width as f32 / laid.stops[1]).ceil() as usize;

                (laid, shape(fonts, &buffer.line(index, columns), scale))
            });
            // Граница символа `column` от левого края кадра; за пределом разложенных колонок - конец строки.
            let stop = |column: usize| number.width + text.stops[column.min(text.stops.len() - 1)];
            if let Some((start, end)) = selection
                && (start.line..=end.line).contains(&index)
            {
                let left = if index == start.line {
                    stop(start.column)
                } else {
                    number.width
                };
                // Выделенный перевод строки показан ещё одной ячейкой.
                let right = if index == end.line {
                    stop(end.column)
                } else {
                    stop(usize::MAX) + number.stops[1]
                };
                canvas.fill(left, right, top, line_height, SELECTION);
            }
            draw(&mut canvas, fonts, glyphs, number, 0.0, top, DIM);
            draw(&mut canvas, fonts, glyphs, text, number.width, top, TEXT);
            if caret && cursor.line == index && cursor.column < text.stops.len() {
                let left = stop(cursor.column);
                let width = (CURSOR_WIDTH * scale).round().max(1.0);
                canvas.fill(left, left + width, top, line_height, CURSOR);
            }
        }
        canvas.pixels[status_top * width..].fill(STATUS_BACKGROUND);
        let status = shape(fonts, status, scale);
        draw(
            &mut canvas,
            fonts,
            glyphs,
            &status,
            0.0,
            status_top as i32,
            DIM,
        );
    }

    /// Ближайшая к точке кадра высотой `height` граница между символами.
    /// `None` - точка вне области текста или её строка не нарисована.
    pub fn locate(
        &self,
        x: f64,
        y: f64,
        height: usize,
        scale: f32,
        editor: &Editor,
    ) -> Option<Cursor> {
        let (line, x, stops) = self.row(x, y, height, scale, editor)?;
        let right = stops.partition_point(|&stop| stop < x);
        let column = match (right.checked_sub(1), stops.get(right)) {
            (Some(left), Some(stop)) if x - stops[left] < stop - x => left,
            (Some(left), None) => left,
            _ => right,
        };

        Some(Cursor { line, column })
    }

    /// Символ, в ячейку которого попала точка; за концом строки - её последний символ.
    pub fn cell(
        &self,
        x: f64,
        y: f64,
        height: usize,
        scale: f32,
        editor: &Editor,
    ) -> Option<Cursor> {
        let (line, x, stops) = self.row(x, y, height, scale, editor)?;
        let right = stops.partition_point(|&stop| stop <= x);
        let column = right.saturating_sub(1).min(stops.len().saturating_sub(2));

        Some(Cursor { line, column })
    }

    /// Строка файла под точкой, положение точки от начала её текста и границы её символов.
    fn row(
        &self,
        x: f64,
        y: f64,
        height: usize,
        scale: f32,
        editor: &Editor,
    ) -> Option<(usize, f32, &[f32])> {
        if y < 0.0 || y as usize >= status_top(height, scale) {
            return None;
        }
        let (first, hidden) = origin(editor, scale);
        let line = (first + (y as usize + hidden) / line_height(scale))
            .min(editor.buffer().line_count() - 1);
        let (number, text) = self.rows.get(&line)?;

        Some((line, x as f32 - number.width, &text.stops))
    }
}

/// Позиция области просмотра в целых пикселях:
/// первая видимая строка и её часть, ушедшая за верхний край.
fn origin(editor: &Editor, scale: f32) -> (usize, usize) {
    let line_height = line_height(scale);
    let offset = (editor.top() * line_height as f64).round() as usize;

    (offset / line_height, offset % line_height)
}

fn shape(fonts: &mut FontSystem, text: &str, scale: f32) -> Laid {
    // ShapeLine паникует на строке из нескольких параграфов разного направления.
    let text: Cow<str> = if text.contains(PARAGRAPH_BREAKS) {
        text.replace(PARAGRAPH_BREAKS, " ").into()
    } else {
        text.into()
    };
    let attrs = AttrsList::new(&Attrs::new().family(Family::Name(FAMILY)));
    let line = ShapeLine::new(fonts, &text, &attrs, Shaping::Basic, TAB_WIDTH)
        .layout(
            FONT_SIZE * scale,
            None,
            Wrap::None,
            None,
            None,
            Hinting::Disabled,
        )
        .swap_remove(0);
    let mut glyphs = line.glyphs;
    let stops = glyphs.iter().map(|glyph| glyph.x).chain([line.w]).collect();
    // У таба нет глифа в шрифте, вместо него рисовалась бы заглушка.
    glyphs.retain(|glyph| text.as_bytes()[glyph.start] != b'\t');

    Laid {
        glyphs,
        baseline: (line_height(scale) as f32 + line.max_ascent - line.max_descent) / 2.0,
        width: line.w,
        stops,
    }
}

/// Рисует разложенную строку от точки (`left`, `top`).
fn draw(
    canvas: &mut Canvas,
    fonts: &mut FontSystem,
    glyphs: &mut SwashCache,
    laid: &Laid,
    left: f32,
    top: i32,
    color: u32,
) {
    for glyph in &laid.glyphs {
        let physical = glyph.physical((left, top as f32 + laid.baseline), 1.0);
        let Some(image) = glyphs.get_image(fonts, physical.cache_key) else {
            continue;
        };
        // Встроенный шрифт без цветных глифов: в `data` один байт покрытия на пиксель.
        let width = image.placement.width as usize;
        let left = physical.x + image.placement.left;
        let top = physical.y - image.placement.top;
        // Видимые колонки глифа.
        let from = (-left).clamp(0, width as i32) as usize;
        let to = (canvas.width as i32 - left).clamp(0, width as i32) as usize;
        if from == to {
            continue;
        }
        for (row, coverage) in image.data.chunks_exact(width).enumerate() {
            let y = top + row as i32;
            if y < 0 {
                continue;
            }
            let start = y as usize * canvas.width + (left + from as i32) as usize;
            let Some(pixels) = canvas.pixels.get_mut(start..start + to - from) else {
                break;
            };
            for (pixel, &alpha) in pixels.iter_mut().zip(&coverage[from..to]) {
                *pixel = blend(*pixel, color, alpha as u32);
            }
        }
    }
}

/// Число строк текста, целиком помещающихся в кадр высотой `height`, не меньше одной.
pub fn page(height: usize, scale: f32) -> usize {
    (status_top(height, scale) / line_height(scale)).max(1)
}

pub fn line_height(scale: f32) -> usize {
    ((LINE_HEIGHT * scale).round() as usize).max(1)
}

/// Верхняя граница строки статуса, она же высота области текста.
fn status_top(height: usize, scale: f32) -> usize {
    height.saturating_sub(line_height(scale))
}

/// Смешивает цвета 0x00RRGGBB; `alpha` от 0 (`under`) до 255 (`over`).
fn blend(under: u32, over: u32, alpha: u32) -> u32 {
    // Вес от 0 до 256, чтобы делить сдвигом; красный и синий считаются одним умножением.
    let alpha = alpha + (alpha >> 7);
    let mix = |mask: u32| (((under & mask) * (256 - alpha) + (over & mask) * alpha) >> 8) & mask;

    mix(0xff00ff) | mix(0x00ff00)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use pepe_core::{Buffer, Command};

    use super::*;

    const WIDTH: usize = 400;
    const ROW: usize = LINE_HEIGHT as usize;

    fn editor(name: &str, content: &str) -> Editor {
        let path = std::env::temp_dir().join(format!("pepe-paint-{}-{name}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        let buffer = Buffer::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        Editor::new(buffer)
    }

    fn frame(name: &str, content: &str, rows: usize) -> Vec<u32> {
        paint(&editor(name, content), rows)
    }

    fn paint(editor: &Editor, rows: usize) -> Vec<u32> {
        let mut pixels = vec![0; WIDTH * ROW * rows];
        Painter::new().paint(&mut pixels, WIDTH, 1.0, Some(editor), true, " статус");

        pixels
    }

    /// Пиксели строки `row` в колонках `columns`.
    fn area(pixels: &[u32], row: usize, columns: std::ops::Range<usize>) -> Vec<u32> {
        (row * ROW..(row + 1) * ROW)
            .flat_map(|y| pixels[y * WIDTH..][columns.clone()].iter().copied())
            .collect()
    }

    #[test]
    fn numbers_are_dim_and_text_is_bright() {
        let pixels = frame("colors", "привет\n", 4);
        let (number, text) = (area(&pixels, 0, 0..30), area(&pixels, 0, 34..WIDTH));

        assert!(number.contains(&DIM) && !number.contains(&TEXT));
        assert!(text.contains(&TEXT) && !text.contains(&DIM));
        assert!(
            area(&pixels, 2, 0..WIDTH)
                .iter()
                .all(|&pixel| pixel == BACKGROUND)
        );
        assert!(area(&pixels, 3, 0..WIDTH).contains(&DIM));
        assert!(!area(&pixels, 3, 0..WIDTH).contains(&BACKGROUND));
    }

    #[test]
    fn tab_stops_do_not_depend_on_line_number_width() {
        let pixels = frame("tabs", &format!("{}\tx\n    x", "\n".repeat(9)), 13);

        assert!(
            area(&pixels, 9, 44..WIDTH)
                .iter()
                .any(|&pixel| pixel != BACKGROUND)
        );
        assert_eq!(area(&pixels, 9, 44..WIDTH), area(&pixels, 10, 44..WIDTH));
    }

    #[test]
    fn paragraph_separators_of_mixed_direction_do_not_panic() {
        frame("bidi", "x\u{2029}שלום\n\u{1c}ש\u{85}x", 4);
    }

    #[test]
    fn blend_spans_from_under_to_over() {
        assert_eq!(blend(BACKGROUND, TEXT, 0), BACKGROUND);
        assert_eq!(blend(BACKGROUND, TEXT, 255), TEXT);
        assert_eq!(blend(0x000000, 0xffffff, 128), 0x808080);
        assert_eq!(blend(0xff0000, 0x0000ff, 64), 0xbf003f);
    }

    #[test]
    fn scrolled_frame_starts_from_the_top_line() {
        let mut editor = editor("scrolled", "x\n\ny");
        editor.apply(Command::Scroll(1.0));
        let pixels = paint(&editor, 4);

        assert!(area(&pixels, 0, 0..30).contains(&DIM));
        assert!(
            area(&pixels, 0, 34..WIDTH)
                .iter()
                .all(|&pixel| pixel == BACKGROUND)
        );
        assert!(
            area(&pixels, 1, 34..WIDTH)
                .iter()
                .any(|&pixel| pixel != BACKGROUND)
        );
        assert!(
            area(&pixels, 2, 0..WIDTH)
                .iter()
                .all(|&pixel| pixel == BACKGROUND)
        );
    }

    #[test]
    fn reused_painter_draws_the_same_as_a_fresh_one() {
        let content: String = (0..200)
            .map(|index| format!("{index} {}\n", "длинная строка ".repeat(40)))
            .collect();
        let mut editor = editor("reuse", &content);
        let mut painter = Painter::new();
        // Сдвиг, возврат на строку, прыжок, затем на месте: кадр шире и другой масштаб.
        for (scroll, width, scale) in [
            (0.0, 250, 1.0),
            (1.3, 250, 1.0),
            (-1.0, 250, 1.0),
            (150.0, 250, 1.0),
            (0.0, WIDTH, 1.0),
            (0.0, WIDTH, 1.5),
        ] {
            editor.apply(Command::Scroll(scroll));
            let frame = |painter: &mut Painter| {
                let mut pixels = vec![0; width * ROW * 6];
                painter.paint(&mut pixels, width, scale, Some(&editor), true, " статус");

                pixels
            };

            assert_eq!(
                frame(&mut painter),
                frame(&mut Painter::new()),
                "прокрутка {scroll}, ширина {width}, масштаб {scale}"
            );
        }
    }

    /// Колонки кадра, в которых курсор нарисован в каждой позиции строки `line` из `len` символов.
    fn cursor_columns(
        editor: &mut Editor,
        painter: &mut Painter,
        line: usize,
        len: usize,
    ) -> Vec<usize> {
        (0..=len)
            .map(|column| {
                editor.apply(Command::Place {
                    cursor: Cursor { line, column },
                    select: false,
                });
                let mut pixels = vec![0; WIDTH * ROW * 6];
                painter.paint(&mut pixels, WIDTH, 1.0, Some(editor), true, " статус");
                let row = &pixels[line * ROW * WIDTH..][..WIDTH];
                let x = row.iter().position(|&pixel| pixel == CURSOR).unwrap();
                let y = (line * ROW + ROW / 2) as f64;

                assert_eq!(
                    painter.locate(x as f64, y, ROW * 6, 1.0, editor),
                    Some(Cursor { line, column })
                );

                x
            })
            .collect()
    }

    #[test]
    fn cursor_advances_one_cell_per_character_and_to_the_tab_stop() {
        let mut editor = editor("cells", "привет\nя🙂z\nя\tz");
        let mut painter = Painter::new();
        let plain = cursor_columns(&mut editor, &mut painter, 0, 6);
        let cell = (plain[6] - plain[0]) as f32 / 6.0;
        let cells = |columns: Vec<usize>| -> Vec<f32> {
            columns
                .iter()
                .map(|&x| ((x - plain[0]) as f32 / cell).round())
                .collect()
        };

        // Курсор в начале строки стоит вплотную к левому краю её первой буквы.
        editor.apply(Command::Place {
            cursor: Cursor { line: 1, column: 0 },
            select: false,
        });
        let mut pixels = vec![0; WIDTH * ROW * 6];
        painter.paint(&mut pixels, WIDTH, 1.0, Some(&editor), true, " статус");
        let ink = (plain[0] - 4..WIDTH)
            .find(|&x| (0..ROW).any(|y| pixels[y * WIDTH + x] != BACKGROUND))
            .unwrap();
        assert!(
            (plain[0]..plain[0] + 3).contains(&ink),
            "{ink} и {}",
            plain[0]
        );

        assert_eq!(cells(plain.clone()), [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(
            cells(cursor_columns(&mut editor, &mut painter, 1, 3)),
            [0.0, 1.0, 2.0, 3.0]
        );
        assert_eq!(
            cells(cursor_columns(&mut editor, &mut painter, 2, 3)),
            [0.0, 1.0, 4.0, 5.0]
        );
    }

    #[test]
    fn click_picks_the_nearest_boundary_also_in_a_scrolled_frame() {
        let mut editor = editor("click", "раз\nдва\nтри\nпривет мир\nпять\nшесть\nсемь");
        let mut painter = Painter::new();
        let stops = cursor_columns(&mut editor, &mut painter, 3, 10);
        editor.apply(Command::Scroll(2.5));
        painter.paint(
            &mut vec![0; WIDTH * ROW * 6],
            WIDTH,
            1.0,
            Some(&editor),
            true,
            " статус",
        );
        // Строка 3 при прокрутке на 2.5 строки занимает пиксели с 11 по 32.
        let locate = |x: f64| painter.locate(x, 20.0, ROW * 6, 1.0, &editor).unwrap();
        let (left, right) = (stops[6] as f64, stops[7] as f64);

        assert_eq!(locate(left + 1.0), Cursor { line: 3, column: 6 });
        assert_eq!(locate(right - 1.0), Cursor { line: 3, column: 7 });
        assert_eq!(locate(0.0), Cursor { line: 3, column: 0 });
        assert_eq!(
            painter
                .locate(left, 5.0, ROW * 6, 1.0, &editor)
                .unwrap()
                .line,
            2
        );
    }

    #[test]
    fn selection_covers_exactly_the_selected_characters_and_line_breaks() {
        let content = "первая\nвторая\n\nчетвёртая";
        let mut painter = Painter::new();
        let mut plain = editor("stops", content);
        let second = cursor_columns(&mut plain, &mut painter, 1, 6);
        let fourth = cursor_columns(&mut plain, &mut painter, 3, 9);
        let cell = second[1] - second[0];

        let mut editor = editor("selection", content);
        let mut place = |line, column, select| {
            let cursor = Cursor { line, column };
            editor.apply(Command::Place { cursor, select });
        };
        place(1, 3, false);
        place(3, 2, true);
        let mut pixels = vec![0; WIDTH * ROW * 6];
        painter.paint(&mut pixels, WIDTH, 1.0, Some(&editor), true, " статус");
        // Колонки кадра, закрашенные выделением в верхнем ряду пикселей строки `line`.
        let selected = |line: usize| -> Vec<usize> {
            (0..WIDTH)
                .filter(|x| pixels[line * ROW * WIDTH + x] == SELECTION)
                .collect()
        };
        // Левый край и ширина сплошной закрашенной полосы.
        let band = |line: usize| {
            let columns = selected(line);
            let left = columns[0];
            assert_eq!(columns, (left..left + columns.len()).collect::<Vec<_>>());

            (left, columns.len())
        };
        // Ширина ячейки дробная, поэтому полоса из целого числа ячеек может быть шире на пиксель.
        let cells =
            |width: usize, count: usize| (count * cell..=count * cell + count).contains(&width);

        assert_eq!(selected(0), []);
        assert_eq!(band(1).0, second[3]);
        assert!(cells(band(1).1, 4), "{:?}", band(1));
        assert_eq!(band(2).0, second[0]);
        assert!(cells(band(2).1, 1), "{:?}", band(2));
        assert_eq!(band(3), (fourth[0], fourth[2] - fourth[0]));
        // Буквы нарисованы поверх выделения.
        let letters = area(&pixels, 1, second[3]..second[6]);
        assert!(letters.iter().any(|&pixel| pixel != SELECTION));
        assert!(!letters.contains(&BACKGROUND));
    }

    #[test]
    fn hidden_caret_leaves_the_rest_of_the_frame_intact() {
        let editor = editor("blink", "привет");
        let mut painter = Painter::new();
        let mut frame = |caret| {
            let mut pixels = vec![0; WIDTH * ROW * 4];
            painter.paint(&mut pixels, WIDTH, 1.0, Some(&editor), caret, " статус");

            pixels
        };
        let (shown, hidden) = (frame(true), frame(false));

        assert!(shown.contains(&CURSOR) && !hidden.contains(&CURSOR));
        assert!(
            shown
                .iter()
                .zip(&hidden)
                .all(|(shown, hidden)| shown == hidden || *shown == CURSOR)
        );
    }

    #[test]
    fn scrolled_in_line_is_located_only_after_its_frame_is_painted() {
        let content: String = (0..50).map(|index| format!("строка {index}\n")).collect();
        let mut editor = editor("fresh", &content);
        let mut painter = Painter::new();
        let line = |painter: &Painter, editor: &Editor| {
            painter
                .locate(60.0, 100.0, ROW * 6, 1.0, editor)
                .map(|cursor| cursor.line)
        };
        let mut pixels = vec![0; WIDTH * ROW * 6];
        painter.paint(&mut pixels, WIDTH, 1.0, Some(&editor), true, " статус");
        assert_eq!(line(&painter, &editor), Some(4));

        editor.apply(Command::Scroll(7.0));
        assert_eq!(line(&painter, &editor), None);
        painter.paint(&mut pixels, WIDTH, 1.0, Some(&editor), true, " статус");
        assert_eq!(line(&painter, &editor), Some(11));
    }

    #[test]
    fn edited_line_is_repainted() {
        let mut editor = editor("edited", "было\nвторая");
        let mut painter = Painter::new();
        let frame = |painter: &mut Painter, editor: &Editor| {
            let mut pixels = vec![0; WIDTH * ROW * 4];
            painter.paint(&mut pixels, WIDTH, 1.0, Some(editor), false, " статус");

            pixels
        };
        let before = frame(&mut painter, &editor);
        editor.apply(Command::SelectAll);
        editor.apply(Command::Insert("стало\nвторая".into()));
        editor.apply(Command::Place {
            cursor: Cursor { line: 0, column: 0 },
            select: false,
        });
        let after = frame(&mut painter, &editor);

        assert_ne!(after, before);
        assert_eq!(after, frame(&mut Painter::new(), &editor));
    }

    #[test]
    fn cursor_beyond_the_laid_columns_is_not_drawn() {
        let mut editor = editor("beyond", &"x".repeat(500));
        editor.apply(Command::Place {
            cursor: Cursor {
                line: 0,
                column: 400,
            },
            select: false,
        });
        let mut pixels = vec![0; WIDTH * ROW * 4];
        Painter::new().paint(&mut pixels, WIDTH, 1.0, Some(&editor), true, " статус");

        assert!(!pixels.contains(&CURSOR));
    }

    #[test]
    fn cell_is_the_character_under_the_point() {
        let mut editor = editor("cell", "foo(бар");
        let mut painter = Painter::new();
        let stops = cursor_columns(&mut editor, &mut painter, 0, 7);
        let cell = |x: usize| {
            painter
                .cell(x as f64, 5.0, ROW * 6, 1.0, &editor)
                .unwrap()
                .column
        };

        // Правая половина последней буквы слова - всё ещё эта буква, а не скобка за ней.
        assert_eq!(cell(stops[3] - 1), 2);
        assert_eq!(cell(stops[3] + 1), 3);
        assert_eq!(cell(0), 0);
        assert_eq!(cell(WIDTH - 1), 6);
    }

    #[test]
    fn click_outside_the_text_is_not_located() {
        let editor = editor("outside", "текст");
        let mut painter = Painter::new();
        painter.paint(
            &mut vec![0; WIDTH * ROW * 4],
            WIDTH,
            1.0,
            Some(&editor),
            true,
            " статус",
        );
        let locate = |x, y| painter.locate(x, y, ROW * 4, 1.0, &editor);

        assert_eq!(locate(0.0, 0.0), Some(Cursor { line: 0, column: 0 }));
        assert_eq!(locate(399.0, 10.0), Some(Cursor { line: 0, column: 5 }));
        assert_eq!(locate(399.0, 60.0), Some(Cursor { line: 0, column: 5 }));
        assert_eq!(locate(100.0, 70.0), None);
        assert_eq!(locate(100.0, -1.0), None);
    }

    #[test]
    fn fractional_scroll_shifts_the_frame_by_pixels() {
        let mut editor = editor("fraction", "один\nдва\nтри\nчетыре\nпять\nшесть");
        let whole = paint(&editor, 6);
        editor.apply(Command::Scroll(0.5));
        let shifted = paint(&editor, 6);
        let (half, text) = (ROW / 2, ROW * 4 * WIDTH);

        assert_eq!(shifted[..text], whole[half * WIDTH..][..text]);
    }

    #[test]
    fn position_a_rounding_error_below_a_line_draws_that_line() {
        let mut editor = editor("rounding", "один\nдва\nтри\nчетыре");
        editor.apply(Command::Scroll(2.0));
        let exact = paint(&editor, 4);
        editor.apply(Command::Scroll(-1e-14));

        assert!(editor.top() < 2.0);
        assert_eq!(paint(&editor, 4), exact);
    }

    #[test]
    fn line_longer_than_the_frame_reaches_its_right_edge() {
        let editor = editor("wide", &"x".repeat(500));
        for scale in [1.0, 1.5] {
            let mut pixels = vec![0; WIDTH * 100];
            Painter::new().paint(&mut pixels, WIDTH, scale, Some(&editor), true, " статус");
            let mut edge = pixels[..WIDTH * 20]
                .chunks(WIDTH)
                .flat_map(|row| &row[WIDTH - 20..]);

            assert!(edge.any(|&pixel| pixel != BACKGROUND), "масштаб {scale}");
        }
    }

    #[test]
    fn frame_lower_than_a_line_is_painted_without_panic() {
        let editor = editor("low", "текст");
        let mut pixels = vec![0; WIDTH * 5];
        Painter::new().paint(&mut pixels, WIDTH, 1.0, Some(&editor), true, " статус");

        assert!(pixels.iter().all(|&pixel| pixel != BACKGROUND));
    }

    #[test]
    fn page_counts_whole_text_rows() {
        assert_eq!(page(1013, 1.0), 45);
        assert_eq!(page(10, 1.0), 1);
    }

    /// Критерии приёмки этапов 2 и 4: `cargo test --release -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn frame_fits_the_budget() {
        const BUDGET: f64 = 8.3;
        let (width, height) = (1920, 1013);
        let line = "    let value = compute(index, &mut state); // комментарий к строке";
        let files = [
            ("обычные строки", format!("{line}\n").repeat(300_000)),
            (
                "строки шире окна",
                format!("{}\n", line.repeat(30)).repeat(10_000),
            ),
        ];
        let mut pixels = vec![0; width * height];
        let page = page(height, 1.0) as f64;
        for (kind, content) in files {
            let mut painter = Painter::new();
            let mut editor = editor("budget", &content);
            let lines = editor.buffer().line_count() as f64;
            // Прокрутка идёт кадр за кадром, поэтому в бюджет должен попасть p99;
            // кадр со всеми новыми строками одиночный, для него проверяется медиана.
            for (name, step, sustained) in [
                ("доезд", 0.3, true),
                ("скролл", 3.3, true),
                ("страница", page, false),
                ("прыжок", 7919.5 * 131.0, false),
            ] {
                let mut times: Vec<f64> = (0..300)
                    .map(|_| {
                        let target = (editor.top() + step) % lines;
                        editor.apply(Command::Scroll(target - editor.top()));
                        let started = Instant::now();
                        painter.paint(&mut pixels, width, 1.0, Some(&editor), true, " статус");

                        started.elapsed().as_secs_f64() * 1e3
                    })
                    .collect();
                times.sort_by(f64::total_cmp);
                let count = times.len();
                let (median, p99) = (times[count / 2], times[count * 99 / 100]);
                println!("{kind}, {name}: медиана {median:.2} мс, p99 {p99:.2} мс");

                let checked = if sustained { p99 } else { median };
                assert!(checked < BUDGET, "{kind}, {name}: {checked:.2} мс");
            }
            // Правка в середине файла: каждый набранный символ сбрасывает кэш строк.
            let middle = (lines / 2.0) as usize;
            editor.apply(Command::Scroll(middle as f64 - editor.top()));
            let cursor = Cursor {
                line: middle + 5,
                column: 10,
            };
            editor.apply(Command::Place {
                cursor,
                select: false,
            });
            let mut times: Vec<f64> = (0..300)
                .map(|_| {
                    let started = Instant::now();
                    editor.apply(Command::Type("я".into()));
                    painter.paint(&mut pixels, width, 1.0, Some(&editor), true, " статус");

                    started.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            times.sort_by(f64::total_cmp);
            let (median, p99) = (times[times.len() / 2], times[times.len() * 99 / 100]);
            println!("{kind}, правка: медиана {median:.2} мс, p99 {p99:.2} мс");

            assert!(median < BUDGET, "{kind}, правка: {median:.2} мс");
        }
    }
}
