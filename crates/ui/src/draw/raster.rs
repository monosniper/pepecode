//! Исполнение списка рисования в точки.

use cosmic_text::{FontSystem, SwashCache};

use super::{
    Area, Display, Fonts, Look,
    display::{Item, Tint},
};
use crate::paint::{
    Canvas,
    glyphs::draw_glyphs,
    kit::{Rasters, squiggle},
};

/// Растры глифов и значков; всё остальное рисуется заново.
pub struct Raster {
    glyphs: SwashCache,
    icons: Rasters,
}

impl Default for Raster {
    fn default() -> Self {
        Raster {
            glyphs: SwashCache::new(),
            icons: Rasters::default(),
        }
    }
}

impl Raster {
    /// Исполняет список `display` в точки 0x00RRGGBB окна `width` на `height` поверх того, что в
    /// них есть.
    pub fn draw(
        &mut self,
        display: &Display,
        (look, fonts): (&Look, &Fonts),
        pixels: &mut [u32],
        (width, height): (usize, usize),
    ) {
        let area = Area {
            left: 0,
            top: 0,
            width,
            height,
        };
        let mut canvas = Canvas::new(pixels, width, area);
        let items = &mut display.items().iter();
        fonts.with(|fonts| self.run(items, &mut canvas, look, fonts));
    }

    /// Примитивы до конца области или списка.
    fn run<'a>(
        &mut self,
        items: &mut impl Iterator<Item = &'a Item>,
        canvas: &mut Canvas,
        look: &Look,
        fonts: &mut FontSystem,
    ) {
        while let Some(item) = items.next() {
            match *item {
                Item::Part(area) => {
                    let part = &mut canvas.part(area.left, area.top, area.width, area.height);
                    self.run(&mut *items, part, look, fonts);
                }
                Item::End => return,
                Item::Fill {
                    edges,
                    top,
                    height,
                    color,
                } => canvas.fill(edges.0, edges.1, top, height, color),
                Item::Veil {
                    edges,
                    top,
                    height,
                    color,
                    alpha,
                } => canvas.veil(edges, (top, height), color, alpha),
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
                Item::Wave {
                    edges,
                    bottom,
                    color,
                } => squiggle(canvas, edges.0, edges.1, bottom, look.scale.ui, color),
                Item::Text {
                    ref line,
                    at,
                    color,
                    slant,
                    ref tint,
                } => {
                    let tint = tint.as_ref();
                    let tint = tint.map(|Tint { spans, base }| (&spans[..], *base, &look.theme));
                    let glyphs = (&mut *fonts, &mut self.glyphs);
                    draw_glyphs(canvas, glyphs, &line.laid, at, (color, slant), tint);
                }
                Item::Icon {
                    icon,
                    size,
                    at,
                    color,
                } => (self.icons).draw(canvas, look.scale.ui, icon, size, at, color),
                Item::Picture {
                    ref pixels,
                    width,
                    at,
                } => canvas.stamp((pixels, width), at),
            }
        }
    }
}
