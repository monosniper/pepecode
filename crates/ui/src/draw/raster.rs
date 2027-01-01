//! Переносит список рисования в точки кадра.

mod scaled_images;
mod zoomed_image;

use std::sync::Mutex;

use super::{
    DrawList, Fonts, UiStyle,
    display::{Item, LineColors},
    placed::{PlacedItem, placed_items},
};
use crate::draw::{
    Rect,
    canvas::{Canvas, squiggle},
    fonts::glyphs::{GlyphCache, SharedFonts, draw_glyphs},
    icons::IconCache,
    overlays::{Shadows, is_dark, scrim},
    parts::viewer::image::ImageView,
    raster::{scaled_images::ScaledImages, zoomed_image::ZoomedImage},
};

/// Кэши рисования: растры глифов и значков, маски теней, картинки. Всё остальное каждый раз
/// рисуется заново.
#[derive(Default)]
pub struct Raster {
    glyphs: GlyphCache,
    icons: IconCache,
    shadows: Shadows,
    /// Последняя картинка, нарисованная в масштабе: следующий кадр анимации рисуется в тот же
    /// буфер.
    zoomed_image: ZoomedImage,
    /// Уменьшенные картинки предпросмотра: они хранятся между кадрами.
    scaled_images: ScaledImages,
}

impl Raster {
    /// Рисует список `display` в точки 0x00RRGGBB окна `width` на `height` поверх того, что в них
    /// уже есть.
    pub fn draw(
        &mut self,
        display: &DrawList,
        (style, fonts): (&UiStyle, &Fonts),
        pixels: &mut [u32],
        (width, height): (usize, usize),
    ) {
        fonts.with_font_system(|fonts| {
            let fonts = &Mutex::new(fonts);
            for PlacedItem { item, area, bounds } in placed_items([display], style, (width, height))
            {
                let mut canvas = Canvas::new(pixels, width, area).clipped(bounds);
                self.draw_item(item, &mut canvas, style, fonts);
            }
        });
    }

    /// Рисует примитив `item` на холсте его области.
    pub(super) fn draw_item(
        &mut self,
        item: &Item,
        canvas: &mut Canvas,
        style: &UiStyle,
        fonts: &SharedFonts,
    ) {
        match *item {
            Item::BeginClip(..) | Item::EndClip => {}
            Item::Fill {
                edges,
                top,
                height,
                color,
            } => canvas.fill(edges.0, edges.1, top, height, color),
            Item::FillAlpha {
                edges,
                top,
                height,
                color,
                alpha,
            } => canvas.fill_alpha(edges, (top, height), color, alpha),
            Item::Round {
                edges,
                top,
                height,
                radius,
                color,
            } => canvas.round(edges, top, height, radius, color),
            Item::Pill {
                edges,
                top,
                height,
                color,
                alpha,
            } => canvas.pill(edges, (top, height), color, alpha),
            Item::Fillet {
                center,
                radius,
                corner_direction,
                color,
            } => canvas.fillet(center, radius, corner_direction, color),
            Item::Ring {
                center,
                radius,
                thick,
                from,
                sweep,
                color,
            } => canvas.ring(center, (radius, thick), (from, sweep), color),
            Item::Squiggle {
                edges,
                bottom,
                color,
            } => squiggle(canvas, edges.0, edges.1, bottom, style.scale.ui, color),
            Item::Text(ref row) => {
                let tint = (row.tint())
                    .map(|LineColors { spans, base }| (&spans[..], *base, &style.theme));
                let glyphs = (fonts, &mut self.glyphs);
                let look = (row.color(), row.font_style());
                draw_glyphs(canvas, glyphs, &row.line().layout, row.at(), look, tint);
            }
            Item::Icon {
                icon,
                size,
                at,
                color,
            } => (self.icons).draw(canvas, style.scale.ui, icon, size, at, color),
            Item::Shadow {
                edges: (left, right),
                top,
                height,
                shape,
            } => {
                let rect = Rect {
                    left,
                    top,
                    width: right - left,
                    height,
                };
                let is_dark_theme = is_dark(style.theme.background);
                (self.shadows).draw(canvas, style.scale.ui, (rect, shape), is_dark_theme);
            }
            Item::Scrim(hole) => {
                let hole = hole.map(|(rect, shape)| {
                    let radius = shape.radius_of(rect, style.scale.ui);

                    ((rect.left, rect.right()), rect.top, rect.height, radius)
                });
                canvas.scrim((0, scrim(style.theme.background)), hole);
            }
            Item::Picture {
                ref pixels,
                width,
                at,
            } => canvas.draw_image((pixels, width), at),
            Item::Page {
                ref picture,
                rows,
                at: (left, top),
            } => canvas.blit((&picture.pixels, picture.width), rows, left, top),
            Item::ZoomedPicture {
                ref picture,
                zoom,
                frame,
                room: size,
            } => {
                let image = ImageView {
                    picture,
                    zoom,
                    frame,
                    video: false,
                };
                let pixels = self.zoomed_image.render(image, size, style.theme.inset);
                canvas.blit((pixels, size.0), size.1, 0, 0);
            }
            Item::ScaledPicture {
                ref picture,
                size,
                at,
            } => {
                let key = (size.0, size.1, style.theme.background);
                let top = at.1 as i32;
                let rows = canvas.rows(top..top + size.1 as i32);
                if rows.is_empty() {
                    return;
                }
                let visible_rows =
                    (rows.start as i64 - at.1) as usize..(rows.end as i64 - at.1) as usize;
                let (pixels, first) = self.scaled_images.get(picture, key, visible_rows);
                canvas.blit((pixels, size.0), size.1, at.0, at.1 + first as i64);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::fonts::code_font::tests::{PLAIN, fonts_with};
    use crate::draw::{DEFAULT_STYLE, FloatingShape, Icon, Label, PixelRect, Size};

    const SIDE: usize = 60;

    /// Кадр, в котором список нарисован поверх цвета `background`.
    fn drawn_pixels(background: u32, draw: impl FnOnce(&mut DrawList)) -> Vec<u32> {
        drawn_pixels_with(&Fonts::new(), background, draw)
    }

    fn drawn_pixels_with(
        fonts: &Fonts,
        background: u32,
        draw: impl FnOnce(&mut DrawList),
    ) -> Vec<u32> {
        let mut list = DrawList::default();
        draw(&mut list);
        let mut pixels = vec![background; SIDE * SIDE];
        Raster::default().draw(&list, (&DEFAULT_STYLE, fonts), &mut pixels, (SIDE, SIDE));

        pixels
    }

    #[test]
    fn nested_parts_shift_and_clip_and_end_in_their_order() {
        let rect = |left, top, width, height| PixelRect {
            left,
            top,
            width,
            height,
        };
        let pixels = drawn_pixels(0, |out| {
            out.part(rect(10, 10, 30, 30), |out| {
                out.part(rect(5, 5, 10, 100), |out| {
                    out.fill((-100.0, 100.0), -100, 1000, 1);
                    out.icon(Icon::Folder, Size::S16, (-8.0, -8), 2);
                });
                out.fill((0.0, 100.0), 0, 2, 3);
            });
            out.fill((0.0, 100.0), 0, 1, 4);
        });
        for (index, &pixel) in pixels.iter().enumerate() {
            let (x, y) = (index % SIDE, index / SIDE);
            let is_in_inner = (15..25).contains(&x) && (15..40).contains(&y);
            let is_in_strip = (10..40).contains(&x) && (10..12).contains(&y);
            match (y, is_in_inner, is_in_strip) {
                (0, ..) => assert_eq!(pixel, 4),
                (_, true, _) => assert!(matches!(pixel, 1 | 2), "{x} {y}"),
                (_, _, true) => assert_eq!(pixel, 3),
                _ => assert_eq!(pixel, 0, "{x} {y}"),
            }
        }
    }

    #[test]
    fn shadow_darkens_around_its_surface_only() {
        let light = 0xffffff;
        let pixels = drawn_pixels(light, |out| {
            out.push(Item::Shadow {
                edges: (20.0, 40.0),
                top: 20,
                height: 20,
                shape: FloatingShape::Popup,
            });
        });
        assert_eq!(pixels[30 * SIDE + 30], light, "под поверхностью");
        assert!(
            pixels[43 * SIDE + 30] < pixels[17 * SIDE + 30],
            "вниз - гуще"
        );
        assert_eq!(pixels[0], light);
    }

    /// Цвет подсветки берётся из участка, а вне участков у текста остаётся своё начертание.
    #[test]
    fn text_outside_highlighted_spans_keeps_its_font_style() {
        let fonts = Fonts::new();
        let text = |font_style, tint| {
            let line = fonts.lay(crate::draw::Face::Code, "код", crate::draw::Scale::DEFAULT);
            drawn_pixels(0, |out| {
                let mut list = DrawList::default();
                list.code(
                    &Label::scrolled(&line, (5.0, 5), (SIDE, SIDE)),
                    0xff_ffff,
                    tint,
                );
                let Item::Text(row) = list.items()[0].clone() else {
                    unreachable!()
                };
                out.push(Item::Text(row.in_style(font_style)));
            })
        };
        let no_spans = || {
            Some(LineColors {
                spans: [].into(),
                base: 0,
            })
        };
        let italic = text(crate::theme::ITALIC, None);
        assert_ne!(italic, text(crate::theme::ROMAN, None));
        assert!(italic == text(crate::theme::ITALIC, no_spans()));
    }

    /// Полужирное видно и у шрифта, в котором такого веса нет.
    #[test]
    fn bold_text_is_heavier_in_any_code_font() {
        for family in [crate::draw::BUILT_IN_CODE_FONT, PLAIN] {
            let fonts = fonts_with(family, false);
            let ink = |font_style| -> u64 {
                let line = fonts.lay(crate::draw::Face::Code, "код", crate::draw::Scale::DEFAULT);
                let pixels = drawn_pixels_with(&fonts, 0, |out| {
                    let label = Label::scrolled(&line, (5.0, 5), (SIDE, SIDE));
                    out.text_runs(&label, |_| (0xff, font_style));
                });

                pixels.into_iter().map(u64::from).sum()
            };
            let (regular, bold) = (ink(crate::theme::ROMAN), ink(crate::theme::BOLD));
            assert!(bold * 10 > regular * 11, "{family}: {regular} {bold}");
        }
    }

    #[test]
    fn picture_is_laid_by_its_own_transparency() {
        let pixels = drawn_pixels(0x102030, |out| {
            out.push(Item::Picture {
                pixels: [0xff_aabbcc, 0x00_ffffff, 0x80_ffffff].into(),
                width: 3,
                at: (58, 1),
            });
            // Верхняя из двух строк стоит над кадром.
            out.push(Item::Picture {
                pixels: [0xff_111111, 0xff_222222].into(),
                width: 1,
                at: (0, -1),
            });
        });
        assert_eq!(pixels[..1], [0x222222]);
        // Третья точка картинки попадает за край кадра.
        assert_eq!(&pixels[SIDE + 58..SIDE + 60], [0xaabbcc, 0x102030]);
        assert_eq!(pixels[2 * SIDE], 0x102030);
    }
}
