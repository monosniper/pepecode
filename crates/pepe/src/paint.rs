use std::{borrow::Cow, sync::Arc};

use cosmic_text::{
    Attrs, AttrsList, Family, FontSystem, Hinting, ShapeLine, Shaping, SwashCache, Wrap, fontdb,
};
use pepe_core::Buffer;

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
        }
    }

    /// `pixels` - кадр шириной `width` (не ноль) в формате 0x00RRGGBB.
    pub fn paint(&mut self, pixels: &mut [u32], width: usize, scale: f32, buffer: Option<&Buffer>) {
        pixels.fill(BACKGROUND);
        let Some(buffer) = buffer else {
            return;
        };
        let line_height = line_height(scale);
        let status_top = (pixels.len() / width).saturating_sub(line_height);
        let rows = status_top.div_ceil(line_height).min(buffer.line_count());
        let digits = buffer.line_count().ilog10() as usize + 1;
        let mut canvas = Canvas { pixels, width };
        for row in 0..rows {
            let top = row * line_height;
            let number = format!(" {:>digits$}  ", row + 1);
            let gutter = self.text(&mut canvas, &number, 0.0, top, scale, DIM);
            self.text(
                &mut canvas,
                &buffer.line(row, width),
                gutter,
                top,
                scale,
                TEXT,
            );
        }
        canvas.pixels[status_top * width..].fill(STATUS_BACKGROUND);
        let status = format!(
            " {} · строк: {}",
            buffer.path().display(),
            buffer.line_count()
        );
        self.text(&mut canvas, &status, 0.0, status_top, scale, DIM);
    }

    /// Рисует одну строку от точки (`left`, `top`) и возвращает её ширину.
    fn text(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        left: f32,
        top: usize,
        scale: f32,
        color: u32,
    ) -> f32 {
        // ShapeLine паникует на строке из нескольких параграфов разного направления.
        let text: Cow<str> = if text.contains(PARAGRAPH_BREAKS) {
            text.replace(PARAGRAPH_BREAKS, " ").into()
        } else {
            text.into()
        };
        let attrs = AttrsList::new(&Attrs::new().family(Family::Name(FAMILY)));
        let lines = ShapeLine::new(&mut self.fonts, &text, &attrs, Shaping::Basic, TAB_WIDTH)
            .layout(
                FONT_SIZE * scale,
                None,
                Wrap::None,
                None,
                None,
                Hinting::Disabled,
            );
        let Some(line) = lines.first() else {
            return 0.0;
        };
        let baseline =
            top as f32 + (line_height(scale) as f32 + line.max_ascent - line.max_descent) / 2.0;
        for glyph in &line.glyphs {
            // У таба нет глифа в шрифте, вместо него рисовалась бы заглушка.
            if text.as_bytes()[glyph.start] == b'\t' {
                continue;
            }
            let physical = glyph.physical((left, baseline), 1.0);
            let Some(image) = self.glyphs.get_image(&mut self.fonts, physical.cache_key) else {
                continue;
            };
            // Встроенный шрифт без цветных глифов: в `data` один байт покрытия на пиксель.
            let left = physical.x + image.placement.left;
            let top = physical.y - image.placement.top;
            let columns = image.placement.width as usize;
            for (index, &alpha) in image.data.iter().enumerate() {
                let x = left + (index % columns) as i32;
                let y = top + (index / columns) as i32;
                if x < 0 || y < 0 || x as usize >= canvas.width {
                    continue;
                }
                if let Some(pixel) = canvas
                    .pixels
                    .get_mut(y as usize * canvas.width + x as usize)
                {
                    *pixel = blend(*pixel, color, alpha as u32);
                }
            }
        }

        line.w
    }
}

fn line_height(scale: f32) -> usize {
    (LINE_HEIGHT * scale).round() as usize
}

fn blend(under: u32, over: u32, alpha: u32) -> u32 {
    let channel = |shift: u32| {
        let (under, over) = (under >> shift & 0xff, over >> shift & 0xff);

        ((under * (255 - alpha) + over * alpha) / 255) << shift
    };

    channel(16) | channel(8) | channel(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: usize = 400;
    const ROW: usize = LINE_HEIGHT as usize;

    fn frame(name: &str, content: &str, rows: usize) -> Vec<u32> {
        let path = std::env::temp_dir().join(format!("pepe-paint-{}-{name}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        let buffer = Buffer::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let mut pixels = vec![0; WIDTH * ROW * rows];
        Painter::new().paint(&mut pixels, WIDTH, 1.0, Some(&buffer));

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
    }
}
