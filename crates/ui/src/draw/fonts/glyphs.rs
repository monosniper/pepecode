//! Шейпинг строк и рисование глифов: моноширинный код, подписи интерфейса, наклон и тени.

use std::{borrow::Cow, sync::Arc};

use cosmic_text::{
    Attrs, AttrsList, CacheKeyFlags, Family, FontSystem, Hinting, LayoutGlyph, LayoutLine,
    ShapeLine, Shaping, SwashCache, SwashContent, Wrap, fontdb,
};
use pepe_core::cells;

use crate::{
    draw::{
        Face, FontDatabase,
        canvas::{Canvas, blend},
    },
    syntax::Span,
    theme::{BOLD, ITALIC, ROMAN, Theme},
};

const CODE_FONT: &[u8] = include_bytes!("../../../assets/JetBrainsMono.ttf");
const UI_FONT: &[u8] = include_bytes!("../../../assets/Onest.ttf");

const TAB_WIDTH: u16 = pepe_core::TAB_WIDTH as u16;
const PARAGRAPH_BREAKS: [char; 7] = ['\n', '\r', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2029}'];

#[derive(Clone)]
pub(crate) struct LaidOutLine {
    pub(in crate::draw) glyphs: Vec<LayoutGlyph>,
    /// Расстояние от верха строки до базовой линии.
    pub(crate) baseline: f32,
    pub width: f32,
    /// Левый край каждого символа и правый край последнего, в порядке символов строки.
    pub(crate) char_edges: Vec<f32>,
    /// Строка, шрифт и высота строки - для списка нарисованного.
    #[cfg(any(test, feature = "drawn"))]
    drawn: (String, &'static str, u16, f32),
}

/// Встроенные шрифты: JetBrains Mono и Onest.
pub(crate) fn own_fonts() -> FontSystem {
    let mut db = fontdb::Database::new();
    db.load_font_source(fontdb::Source::Binary(Arc::new(CODE_FONT)));
    db.load_font_source(fontdb::Source::Binary(Arc::new(UI_FONT)));

    FontSystem::new_with_locale_and_db("en-US".into(), db)
}

/// Строка без разделителей параграфов: на строке из нескольких параграфов разного направления
/// ShapeLine паникует. Символ заменяется пробелом той же длины в байтах: байты глифов остаются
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

/// Раскладывает строку начертанием `face` при масштабе `scale` и размере кода `code`.
pub(crate) fn shape_at(
    fonts: &mut FontSystem,
    text: &str,
    face: Face,
    (scale, code): (f32, f32),
) -> LaidOutLine {
    let (family, size, _, weight) = face.spec();
    let font = Font {
        family,
        size: size * scale * face.zoom(code),
        line: face.line_at(scale, code) as f32,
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
/// берёт ширины исходного начертания, без веса), моноширинные - простым и по сетке ячеек
/// (`grid`).
pub(crate) fn shape_font(fonts: &mut FontSystem, text: &str, font: Font) -> LaidOutLine {
    let text = unbroken(text);
    let attrs = Attrs::new()
        .family(Family::Name(font.family))
        .weight(cosmic_text::Weight(font.weight));
    let attrs = AttrsList::new(&attrs);
    let mono = font.family != "Onest";
    let shaping = match mono {
        true => Shaping::Basic,
        false => Shaping::Advanced,
    };
    let line = lay(fonts, &text, &attrs, shaping, font.size);
    let (mut glyphs, stops, width, metrics) = match mono && !text.is_ascii() {
        true => grid(fonts, &text, &attrs, font.size, line.glyphs),
        false => {
            let stops = char_stops(&text, &line.glyphs, line.w);
            let metrics = (line.max_ascent, line.max_descent);

            (line.glyphs, stops, line.w, metrics)
        }
    };
    // У таба нет глифа в шрифте, вместо него рисовалась бы заглушка.
    glyphs.retain(|glyph| text.as_bytes()[glyph.start] != b'\t');

    LaidOutLine {
        glyphs,
        baseline: (font.line + metrics.0 - metrics.1) / 2.0,
        width,
        char_edges: stops,
        #[cfg(any(test, feature = "drawn"))]
        drawn: (text.into_owned(), font.family, font.weight, font.line),
    }
}

/// Строка `text`, разложенная в один ряд.
fn lay(
    fonts: &mut FontSystem,
    text: &str,
    attrs: &AttrsList,
    shaping: Shaping,
    size: f32,
) -> LayoutLine {
    ShapeLine::new(fonts, text, attrs, shaping, TAB_WIDTH)
        .layout(size, None, Wrap::None, None, None, Hinting::Disabled)
        .swap_remove(0)
}

/// Левые края символов `text` и правый край последнего по глифам `glyphs`: символ внутри
/// кластера (эмодзи из нескольких символов, лигатура) стоит у края кластера.
fn char_stops(text: &str, glyphs: &[LayoutGlyph], width: f32) -> Vec<f32> {
    let edges: Vec<f32> = match glyphs.len() == text.chars().count() {
        true => glyphs.iter().map(|glyph| glyph.x).collect(),
        false => (text.char_indices())
            .scan(0.0, |last, (byte, _)| {
                let cluster = glyphs.iter().find(|it| (it.start..it.end).contains(&byte));
                *last = cluster.map_or(*last, |glyph| glyph.x);

                Some(*last)
            })
            .collect(),
    };

    [edges, vec![width]].concat()
}

/// Глифы, края символов, ширина и (подъём, спуск) строки.
type Grid = (Vec<LayoutGlyph>, Vec<f32>, f32, (f32, f32));

/// Моноширинная строка не из ASCII по сетке ячеек (`cells`): глиф шрифта кода встаёт в свою
/// ячейку, а графема, которой нет в шрифте кода или которая не в одну ячейку (эмодзи, CJK, символ
/// с ударением), раскладывается полным шейпингом с запасными шрифтами и встаёт посередине своих
/// ячеек; остальная строка от неё не сдвигается. `simple` - глифы простого шейпинга строки.
fn grid(
    fonts: &mut FontSystem,
    text: &str,
    attrs: &AttrsList,
    size: f32,
    mut simple: Vec<LayoutGlyph>,
) -> Grid {
    let zero = lay(fonts, "0", attrs, Shaping::Basic, size);
    let (cell, code) = (zero.glyphs.first()).map_or((zero.w, None), |it| (it.w, Some(it.font_id)));
    simple.sort_by_key(|glyph| glyph.start);
    let mut simple = simple.into_iter().peekable();
    let (mut glyphs, mut stops, mut run) = (Vec::new(), Vec::new(), Vec::new());
    let mut end = 0;
    for sign in cells::graphemes(text, 0) {
        let bytes = sign.byte + sign.text.len();
        let own: Vec<LayoutGlyph> =
            std::iter::from_fn(|| simple.next_if(|it| it.start < bytes)).collect();
        let left = sign.cell as f32 * cell;
        stops.extend(std::iter::repeat_n(left, sign.next() - sign.column));
        end = sign.end;
        let plain = match &own[..] {
            [glyph] => {
                sign.end - sign.cell == 1
                    && sign.text.chars().nth(1).is_none()
                    && glyph.glyph_id != 0
                    && Some(glyph.font_id) == code
            }
            _ => false,
        };
        if plain || sign.text == "\t" {
            place_run(fonts, (text, attrs, size, cell), &run, &mut glyphs);
            run.clear();
        }
        match (plain, own.into_iter().next()) {
            (true, Some(mut glyph)) => {
                glyph.x = left;
                glyphs.push(glyph);
            }
            _ if sign.text == "\t" => {}
            _ => run.push(sign),
        }
    }
    place_run(fonts, (text, attrs, size, cell), &run, &mut glyphs);
    stops.push(end as f32 * cell);

    (
        glyphs,
        stops,
        end as f32 * cell,
        (zero.max_ascent, zero.max_descent),
    )
}

/// Раскладывает графемы `run` (подряд в `text`) полным шейпингом и ставит глифы каждой
/// посередине её ячеек шириной `cell`.
fn place_run(
    fonts: &mut FontSystem,
    (text, attrs, size, cell): (&str, &AttrsList, f32, f32),
    run: &[cells::Grapheme],
    out: &mut Vec<LayoutGlyph>,
) {
    let (Some(first), Some(last)) = (run.first(), run.last()) else {
        return;
    };
    let base = first.byte;
    let part = &text[base..last.byte + last.text.len()];
    let mut shaped = lay(fonts, part, attrs, Shaping::Advanced, size).glyphs;
    shaped.sort_by_key(|glyph| glyph.start);
    let mut shaped = shaped.into_iter().peekable();
    for sign in run {
        let bytes = sign.byte - base + sign.text.len();
        let mut own: Vec<LayoutGlyph> =
            std::iter::from_fn(|| shaped.next_if(|it| it.start < bytes)).collect();
        let left = own.iter().map(|it| it.x).fold(f32::INFINITY, f32::min);
        let right = own
            .iter()
            .map(|it| it.x + it.w)
            .fold(f32::NEG_INFINITY, f32::max);
        let room = (sign.end - sign.cell) as f32 * cell;
        let shift = sign.cell as f32 * cell + (room - (right - left)) / 2.0 - left;
        for glyph in &mut own {
            glyph.x += shift;
            (glyph.start, glyph.end) = (glyph.start + base, glyph.end + base);
        }
        out.extend(own);
    }
}

/// Добавляет шрифты системы `system` запасными, кроме одноимённых встроенным.
pub(crate) fn add_system(fonts: &mut FontSystem, system: &FontDatabase) {
    let db = fonts.db_mut();
    for face in system.faces() {
        let own = (face.families.iter())
            .any(|(name, _)| matches!(name.as_str(), "JetBrains Mono" | "Onest"));
        if !own {
            db.push_face_info(face.clone());
        }
    }
}

pub(crate) fn draw_glyphs(
    canvas: &mut Canvas,
    (fonts, glyphs): (&mut FontSystem, &mut SwashCache),
    laid: &LaidOutLine,
    (left, top): (f32, i32),
    (color, plain): (u32, u8),
    tint: Option<(&[Span], usize, &Theme)>,
) {
    #[cfg(any(test, feature = "drawn"))]
    {
        let (text, family, weight, line) = laid.drawn.clone();
        let kind = crate::draw::draw_log::Kind::Text {
            text,
            family,
            weight,
        };
        let place = (left, top as f32, left + laid.width, top as f32 + line);
        crate::draw::draw_log::log_drawn(kind, canvas.rect, place, color);
    }
    let mut span = 0;
    for glyph in &laid.glyphs {
        // Участок под глифом ищется с прошлого места: в тексте слева направо глифы идут
        // по порядку байтов.
        let (color, font_style) = tint.map_or((color, plain), |(spans, base, theme)| {
            let byte = (base + glyph.start) as u32;
            while spans.get(span).is_some_and(|&(_, end, _)| end <= byte) {
                span += 1;
            }
            match spans.get(span) {
                Some(&(start, _, class)) if start <= byte => {
                    (theme.syntax[class.index()], theme.font_style[class.index()])
                }
                _ => (color, ROMAN),
            }
        });
        // Глифы за левым или правым краем кадра не ищутся в кэше растров; запас в ширину глифа
        // оставляет выступающие за свою ячейку части.
        if left + glyph.x + 2.0 * glyph.w < 0.0
            || left + glyph.x - glyph.w >= canvas.rect.width as f32
        {
            continue;
        }
        let mut physical = glyph.physical((left, top as f32 + laid.baseline), 1.0);
        match font_style {
            ITALIC => physical.cache_key.flags |= CacheKeyFlags::FAKE_ITALIC,
            BOLD => physical.cache_key.font_weight = fontdb::Weight::BOLD,
            _ => {}
        }
        let Some(image) = glyphs.get_image(fonts, physical.cache_key) else {
            continue;
        };
        // Маска - байт покрытия на пиксель, цветной глиф (эмодзи) и маска по субпикселям -
        // четыре байта.
        let depth = match image.content {
            SwashContent::Mask => 1,
            SwashContent::Color | SwashContent::SubpixelMask => 4,
        };
        let width = image.placement.width as usize;
        let left = physical.x + image.placement.left;
        let top = physical.y - image.placement.top;
        // Видимые колонки глифа.
        let from = (-left).clamp(0, width as i32) as usize;
        let to = (canvas.rect.width as i32 - left).clamp(0, width as i32) as usize;
        if from == to || width == 0 {
            continue;
        }
        #[cfg(any(test, feature = "drawn"))]
        if image.content == SwashContent::Color {
            let (x, y) = (left as f32, top as f32);
            let height = image.placement.height as f32;
            let place = (x, y, x + width as f32, y + height);
            crate::draw::draw_log::log_drawn(
                crate::draw::draw_log::Kind::ColorGlyph,
                canvas.rect,
                place,
                0,
            );
        }
        for (row, data) in image.data.chunks_exact(width * depth).enumerate() {
            let y = top + row as i32;
            if y < 0 {
                continue;
            }
            let start = (left + from as i32) as usize;
            let Some(pixels) = canvas.row(y as usize).get_mut(start..start + to - from) else {
                break;
            };
            let data = &data[from * depth..to * depth];
            match image.content {
                SwashContent::Mask => {
                    for (pixel, &alpha) in pixels.iter_mut().zip(data) {
                        *pixel = blend(*pixel, color, u32::from(alpha));
                    }
                }
                // Свой цвет глифа с его прозрачностью, цвет текста не участвует.
                SwashContent::Color => {
                    for (pixel, &[red, green, blue, alpha]) in
                        pixels.iter_mut().zip(data.as_chunks().0)
                    {
                        let own = u32::from_be_bytes([0, red, green, blue]);
                        *pixel = blend(*pixel, own, u32::from(alpha));
                    }
                }
                // Покрытие у каждого канала своё.
                SwashContent::SubpixelMask => {
                    for (pixel, &[red, green, blue, _]) in pixels.iter_mut().zip(data.as_chunks().0)
                    {
                        let under = *pixel;
                        let channel =
                            |mask: u32, alpha: u8| blend(under, color, u32::from(alpha)) & mask;
                        *pixel = channel(0xff0000, red)
                            | channel(0x00ff00, green)
                            | channel(0x0000ff, blue);
                    }
                }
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
