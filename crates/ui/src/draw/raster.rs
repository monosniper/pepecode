//! Переносит список рисования в точки кадра.

mod scaled_images;
mod zoomed_image;

use cosmic_text::{FontSystem, SwashCache};

use super::{
    DrawList, Fonts, PixelRect, UiStyle,
    display::{Item, LineColors},
};
use crate::draw::{
    Rect,
    canvas::{Canvas, squiggle},
    fonts::glyphs::draw_glyphs,
    icons::IconCache,
    overlays::{Shadows, is_dark, scrim},
    parts::viewer::image::ImageView,
    raster::{scaled_images::ScaledImages, zoomed_image::ZoomedImage},
};

/// Кэши рисования: растры глифов и значков, маски теней, картинки. Всё остальное каждый раз
/// рисуется заново.
pub struct Raster {
    glyphs: SwashCache,
    icons: IconCache,
    shadows: Shadows,
    /// Последняя картинка, нарисованная в масштабе: следующий кадр анимации рисуется в тот же
    /// буфер.
    zoomed_image: ZoomedImage,
    /// Уменьшенные картинки предпросмотра: они хранятся между кадрами.
    // Для каждой картинки хранится один размер, и старые не вытесняются. Если памяти станет мало,
    // их можно забывать по кадрам.
    scaled_images: ScaledImages,
}

impl Default for Raster {
    fn default() -> Self {
        Raster {
            glyphs: SwashCache::new(),
            icons: IconCache::default(),
            shadows: Shadows::default(),
            zoomed_image: ZoomedImage::default(),
            scaled_images: ScaledImages::default(),
        }
    }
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
        let rect = PixelRect {
            left: 0,
            top: 0,
            width,
            height,
        };
        let mut canvas = Canvas::new(pixels, width, rect);
        let items = &mut display.items().iter();
        fonts.with_font_system(|fonts| self.draw_items(items, &mut canvas, style, fonts));
    }

    /// Рисует примитивы до конца вложенной области или до конца списка.
    fn draw_items<'a>(
        &mut self,
        items: &mut impl Iterator<Item = &'a Item>,
        canvas: &mut Canvas,
        style: &UiStyle,
        fonts: &mut FontSystem,
    ) {
        while let Some(item) = items.next() {
            match *item {
                Item::BeginClip(area) => {
                    let part = &mut canvas.sub_area(area.left, area.top, area.width, area.height);
                    self.draw_items(&mut *items, part, style, fonts);
                }
                Item::EndClip => return,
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
                    toward,
                    color,
                } => canvas.fillet(center, radius, toward, color),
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
                Item::Text {
                    ref line,
                    at,
                    color,
                    font_style,
                    ref tint,
                } => {
                    let tint = tint.as_ref();
                    let tint =
                        tint.map(|LineColors { spans, base }| (&spans[..], *base, &style.theme));
                    let glyphs = (&mut *fonts, &mut self.glyphs);
                    draw_glyphs(canvas, glyphs, &line.laid, at, (color, font_style), tint);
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
                Item::Scrim {
                    edges: (left, right),
                    top,
                    height,
                    shape: floating_shape,
                } => {
                    let rect = Rect {
                        left,
                        top,
                        width: right - left,
                        height,
                    };
                    let alpha = scrim(style.theme.background);
                    let hole = (
                        (left, right),
                        top,
                        height,
                        floating_shape.radius_of(rect, style.scale.ui),
                    );
                    canvas.scrim((0, alpha), Some(hole));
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
                    let pixels = self.scaled_images.get(picture, key);
                    canvas.blit((pixels, size.0), size.1, at.0, at.1);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, FloatingShape, Icon, Size};

    const SIDE: usize = 60;

    /// Кадр, в котором список нарисован поверх цвета `background`.
    fn drawn(background: u32, draw: impl FnOnce(&mut DrawList)) -> Vec<u32> {
        let mut list = DrawList::default();
        draw(&mut list);
        let mut pixels = vec![background; SIDE * SIDE];
        let fonts = Fonts::new();
        Raster::default().draw(&list, (&DEFAULT_STYLE, &fonts), &mut pixels, (SIDE, SIDE));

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
        let pixels = drawn(0, |out| {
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
        let pixels = drawn(light, |out| {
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

    #[test]
    fn picture_is_laid_by_its_own_transparency() {
        let pixels = drawn(0x102030, |out| {
            out.push(Item::Picture {
                pixels: [0xff_aabbcc, 0x00_ffffff, 0x80_ffffff].into(),
                width: 3,
                at: (58, 1),
            });
        });
        // Третья точка картинки попадает за край кадра.
        assert_eq!(&pixels[SIDE + 58..SIDE + 60], [0xaabbcc, 0x102030]);
        assert_eq!(pixels[2 * SIDE], 0x102030);
    }
}
