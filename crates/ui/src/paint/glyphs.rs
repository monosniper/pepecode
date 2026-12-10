//! Шейпинг строк и рисование глифов: моноширинный код, подписи интерфейса, наклон и тени.

use std::borrow::Cow;

use cosmic_text::{
    Attrs, AttrsList, CacheKeyFlags, Family, FontSystem, Hinting, ShapeLine, Shaping, SwashCache,
    Wrap, fontdb,
};

use super::{Face, LaidOutLines, PARAGRAPH_BREAKS, Painter, TAB_WIDTH, kit};
use crate::{
    syntax::Span,
    theme::{BOLD, ITALIC, ROMAN, Theme},
};
use kit::{Canvas, blend};

pub(super) fn shape(fonts: &mut FontSystem, text: &str, scale: f32) -> LaidOutLines {
    shape_with(fonts, text, scale, Face::Code)
}

/// Строка без разделителей параграфов: на строке из нескольких параграфов разного направления
/// ShapeLine паникует. Знак заменяется пробелом той же длины в байтах: байты глифов остаются
/// байтами исходной строки, по ним ищутся участки цвета.
fn unbroken(text: &str) -> Cow<'_, str> {
    if !text.contains(PARAGRAPH_BREAKS) {
        return text.into();
    }

    (text.chars())
        .map(|sign| match sign {
            '\u{85}' => '\u{a0}',
            '\u{2029}' => '\u{2007}',
            sign if PARAGRAPH_BREAKS.contains(&sign) => ' ',
            sign => sign,
        })
        .collect::<String>()
        .into()
}

/// Раскладывает строку начертанием `face`.
pub(super) fn shape_with(
    fonts: &mut FontSystem,
    text: &str,
    scale: f32,
    face: Face,
) -> LaidOutLines {
    let (family, size, _, weight) = face.spec();
    let font = Font {
        family,
        size: size * scale * face.zoom(),
        line: face.line(scale) as f32,
        weight,
    };

    shape_font(fonts, text, font)
}

/// Шрифт строки в пикселях: семейство, кегль, высота строки, вес.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Font {
    pub(crate) family: &'static str,
    pub(crate) size: f32,
    pub(crate) line: f32,
    pub(crate) weight: u16,
}

/// Раскладывает строку шрифтом `font`. Onest - полным шейпингом (у вариативного шрифта Basic
/// берёт ширины исходного начертания, без веса), моноширинные - простым.
pub(super) fn shape_font(fonts: &mut FontSystem, text: &str, font: Font) -> LaidOutLines {
    let text = unbroken(text);
    let attrs = Attrs::new()
        .family(Family::Name(font.family))
        .weight(cosmic_text::Weight(font.weight));
    let attrs = AttrsList::new(&attrs);
    let shaping = match font.family {
        "Onest" => Shaping::Advanced,
        _ => Shaping::Basic,
    };
    let line = ShapeLine::new(fonts, &text, &attrs, shaping, TAB_WIDTH)
        .layout(font.size, None, Wrap::None, None, None, Hinting::Disabled)
        .swap_remove(0);
    let mut glyphs = line.glyphs;
    let stops = glyphs.iter().map(|glyph| glyph.x).chain([line.w]).collect();
    // У таба нет глифа в шрифте, вместо него рисовалась бы заглушка.
    glyphs.retain(|glyph| text.as_bytes()[glyph.start] != b'\t');

    LaidOutLines {
        glyphs,
        baseline: (font.line + line.max_ascent - line.max_descent) / 2.0,
        width: line.w,
        stops,
        #[cfg(any(test, feature = "drawn"))]
        drawn: (text.into_owned(), font.family, font.weight, font.line),
    }
}

impl Painter {
    /// Пишет подпись `text` начертанием `face` от точки `at` (верх строки начертания) цветом
    /// `color` через кэш подписей; возвращает её ширину.
    pub(super) fn write(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        face: Face,
        text: impl AsRef<str>,
        (x, y): (f32, i32),
        color: u32,
    ) -> f32 {
        let laid = kit::label(&mut self.labels, &mut self.fonts, face, text, scale);
        draw(canvas, &mut self.fonts, &mut self.glyphs, laid, x, y, color);

        laid.width
    }

    /// Ширина подписи `text` начертанием `face`: из того же кэша, что и `write`.
    pub(super) fn measure(&mut self, face: Face, text: impl AsRef<str>, scale: f32) -> f32 {
        kit::label(&mut self.labels, &mut self.fonts, face, text, scale).width
    }
}

/// Рисует разложенную строку от точки (`left`, `top`) одним цветом.
pub(super) fn draw(
    canvas: &mut Canvas,
    fonts: &mut FontSystem,
    glyphs: &mut SwashCache,
    laid: &LaidOutLines,
    left: f32,
    top: i32,
    color: u32,
) {
    draw_tinted(canvas, fonts, glyphs, laid, (left, top), color, None);
}

/// Рисует разложенную строку от точки. `tint` - подсветка синтаксиса: участки
/// строки файла, байт строки, с которого начинается разложенное окно, и тема с цветами и
/// начертаниями видов; глиф вне участков рисуется цветом `color`. Курсив наклоняет глиф, а
/// полужирный берёт вес вариативного шрифта: ширина глифа моноширинного шрифта от этого не
/// меняется, раскладка остаётся прежней.
pub(super) fn draw_tinted(
    canvas: &mut Canvas,
    fonts: &mut FontSystem,
    glyphs: &mut SwashCache,
    laid: &LaidOutLines,
    (left, top): (f32, i32),
    color: u32,
    tint: Option<(&[Span], usize, &Theme)>,
) {
    draw_glyphs(
        canvas,
        (fonts, glyphs),
        laid,
        (left, top),
        (color, ROMAN),
        tint,
    );
}

/// Рисует разложенную строку от точки одним цветом; `slant` - курсив или полужирный поверх.
pub(super) fn draw_slanted(
    canvas: &mut Canvas,
    (fonts, glyphs): (&mut FontSystem, &mut SwashCache),
    laid: &LaidOutLines,
    at: (f32, i32),
    (color, slant): (u32, u8),
) {
    draw_glyphs(canvas, (fonts, glyphs), laid, at, (color, slant), None);
}

pub(super) fn draw_glyphs(
    canvas: &mut Canvas,
    (fonts, glyphs): (&mut FontSystem, &mut SwashCache),
    laid: &LaidOutLines,
    (left, top): (f32, i32),
    (color, plain): (u32, u8),
    tint: Option<(&[Span], usize, &Theme)>,
) {
    #[cfg(any(test, feature = "drawn"))]
    {
        let (text, family, weight, line) = laid.drawn.clone();
        let kind = super::drawn::Kind::Text {
            text,
            family,
            weight,
        };
        let place = (left, top as f32, left + laid.width, top as f32 + line);
        super::drawn::note(kind, canvas.area, place, color);
    }
    let mut span = 0;
    for glyph in &laid.glyphs {
        // Участок под глифом ищется с прошлого места: в тексте слева направо глифы идут
        // по порядку байтов.
        let (color, slant) = tint.map_or((color, plain), |(spans, base, theme)| {
            let byte = (base + glyph.start) as u32;
            while spans.get(span).is_some_and(|&(_, end, _)| end <= byte) {
                span += 1;
            }
            match spans.get(span) {
                Some(&(start, _, class)) if start <= byte => {
                    (theme.syntax[class.index()], theme.slant[class.index()])
                }
                _ => (color, ROMAN),
            }
        });
        // Глифы за левым или правым краем кадра не ищутся в кэше растров; запас в ширину глифа
        // оставляет выступающие за свою ячейку части.
        if left + glyph.x + 2.0 * glyph.w < 0.0
            || left + glyph.x - glyph.w >= canvas.area.width as f32
        {
            continue;
        }
        let mut physical = glyph.physical((left, top as f32 + laid.baseline), 1.0);
        match slant {
            ITALIC => physical.cache_key.flags |= CacheKeyFlags::FAKE_ITALIC,
            BOLD => physical.cache_key.font_weight = fontdb::Weight::BOLD,
            _ => {}
        }
        let Some(image) = glyphs.get_image(fonts, physical.cache_key) else {
            continue;
        };
        // Встроенный шрифт без цветных глифов: в `data` один байт покрытия на пиксель.
        let width = image.placement.width as usize;
        let left = physical.x + image.placement.left;
        let top = physical.y - image.placement.top;
        // Видимые колонки глифа.
        let from = (-left).clamp(0, width as i32) as usize;
        let to = (canvas.area.width as i32 - left).clamp(0, width as i32) as usize;
        if from == to {
            continue;
        }
        for (row, coverage) in image.data.chunks_exact(width).enumerate() {
            let y = top + row as i32;
            if y < 0 {
                continue;
            }
            let start = (left + from as i32) as usize;
            let Some(pixels) = canvas.row(y as usize).get_mut(start..start + to - from) else {
                break;
            };
            for (pixel, &alpha) in pixels.iter_mut().zip(&coverage[from..to]) {
                *pixel = blend(*pixel, color, alpha as u32);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::*;

    #[test]
    fn paragraph_breaks_become_spaces_of_the_same_byte_length() {
        let text = "a\u{85}b\u{2029}c\rd";
        let plain = unbroken(text);
        assert_eq!(plain.len(), text.len());
        assert!(!plain.contains(PARAGRAPH_BREAKS));
        assert_eq!(plain.find('c'), text.find('c'));
        assert!(matches!(unbroken("abc"), Cow::Borrowed(_)));
    }
}
