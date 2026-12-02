use std::{borrow::Cow, collections::HashMap, sync::Arc};

use cosmic_text::{
    Attrs, AttrsList, Family, FontSystem, Hinting, LayoutGlyph, ShapeLine, Shaping, SwashCache,
    Wrap, fontdb,
};
use pepe_core::Editor;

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

pub struct Painter {
    fonts: FontSystem,
    glyphs: SwashCache,
    /// Разложенные номер и текст видимых строк файла по индексу строки.
    rows: HashMap<usize, (Laid, Laid)>,
    /// Ширина кадра и масштаб, для которых разложены `rows`.
    rows_for: (usize, f32),
}

struct Laid {
    glyphs: Vec<LayoutGlyph>,
    /// Расстояние от верха строки до базовой линии.
    baseline: f32,
    width: f32,
}

struct Canvas<'a> {
    pixels: &'a mut [u32],
    width: usize,
}

impl Painter {
    pub fn new() -> Self {
        let mut db = fontdb::Database::new();
        db.load_font_source(fontdb::Source::Binary(Arc::new(FONT)));

        Self {
            fonts: FontSystem::new_with_locale_and_db("en-US".into(), db),
            glyphs: SwashCache::new(),
            rows: HashMap::new(),
            rows_for: (0, 0.0),
        }
    }

    /// `pixels` - кадр шириной `width` (не ноль) в формате 0x00RRGGBB.
    pub fn paint(&mut self, pixels: &mut [u32], width: usize, scale: f32, editor: Option<&Editor>) {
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
        if *rows_for != (width, scale) {
            rows.clear();
            *rows_for = (width, scale);
        }
        let buffer = editor.buffer();
        let line_height = line_height(scale);
        let status_top = status_top(pixels.len() / width, scale);
        // Позиция в целых пикселях: первая видимая строка и её часть, ушедшая за верхний край.
        let offset = (editor.top() * line_height as f64).round() as usize;
        let (first, hidden) = (offset / line_height, offset % line_height);
        let count = (status_top + hidden)
            .div_ceil(line_height)
            .min(buffer.line_count() - first);
        let digits = buffer.line_count().ilog10() as usize + 1;
        let mut canvas = Canvas { pixels, width };
        rows.retain(|index, _| (first..first + count).contains(index));
        for index in first..first + count {
            let top = ((index - first) * line_height) as i32 - hidden as i32;
            let (number, text) = rows.entry(index).or_insert_with(|| {
                let number = format!(" {:>digits$}  ", index + 1);
                let laid = shape(fonts, &number, scale);
                // Шрифт моноширинный: ширина символа - ширина номера, делённая на его длину.
                let columns = (width as f32 * number.len() as f32 / laid.width).ceil() as usize;

                (laid, shape(fonts, &buffer.line(index, columns), scale))
            });
            draw(&mut canvas, fonts, glyphs, number, 0.0, top, DIM);
            draw(&mut canvas, fonts, glyphs, text, number.width, top, TEXT);
        }
        canvas.pixels[status_top * width..].fill(STATUS_BACKGROUND);
        let status = format!(
            " {} · строк: {}",
            buffer.path().display(),
            buffer.line_count()
        );
        let status = shape(fonts, &status, scale);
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
    // У таба нет глифа в шрифте, вместо него рисовалась бы заглушка.
    glyphs.retain(|glyph| text.as_bytes()[glyph.start] != b'\t');

    Laid {
        glyphs,
        baseline: (line_height(scale) as f32 + line.max_ascent - line.max_descent) / 2.0,
        width: line.w,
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
        Painter::new().paint(&mut pixels, WIDTH, 1.0, Some(editor));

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
                painter.paint(&mut pixels, width, scale, Some(&editor));

                pixels
            };

            assert_eq!(
                frame(&mut painter),
                frame(&mut Painter::new()),
                "прокрутка {scroll}, ширина {width}, масштаб {scale}"
            );
        }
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
            Painter::new().paint(&mut pixels, WIDTH, scale, Some(&editor));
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
        Painter::new().paint(&mut pixels, WIDTH, 1.0, Some(&editor));

        assert!(pixels.iter().all(|&pixel| pixel != BACKGROUND));
    }

    #[test]
    fn page_counts_whole_text_rows() {
        assert_eq!(page(1013, 1.0), 45);
        assert_eq!(page(10, 1.0), 1);
    }

    /// Критерий приёмки этапа 2: `cargo test --release -- --ignored --nocapture`.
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
                        painter.paint(&mut pixels, width, 1.0, Some(&editor));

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
        }
    }
}
