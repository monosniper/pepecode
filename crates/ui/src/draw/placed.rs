//! Место примитива в кадре: в какой области он лежит, куда рисует, что закрывает и чем отличается
//! от другого.

use std::{
    hash::{Hash, Hasher},
    mem::discriminant,
    sync::Arc,
};

use super::{DrawList, Item, PixelRect, UiStyle};

/// Примитив вместе с областью кадра, от угла которой отсчитаны его места.
#[derive(Clone, Copy)]
pub(super) struct PlacedItem<'a> {
    pub(super) item: &'a Item,
    pub(super) area: PixelRect,
    /// Вне этого прямоугольника кадра примитив не рисует.
    pub(super) bounds: PixelRect,
}

/// Примитивы списков `lists` по порядку рисования в кадре размера `size`.
pub(super) fn placed_items<'a>(
    lists: impl IntoIterator<Item = &'a DrawList>,
    style: &UiStyle,
    size: (usize, usize),
) -> Vec<PlacedItem<'a>> {
    let window = PixelRect {
        width: size.0,
        height: size.1,
        ..PixelRect::default()
    };
    let (mut placed_items, mut outer_areas) = (Vec::new(), Vec::new());
    for list in lists {
        let mut area = window;
        outer_areas.clear();
        for item in list.items() {
            match item {
                Item::BeginClip(part, _) => {
                    outer_areas.push(area);
                    area = area.intersection(PixelRect {
                        left: area.left.saturating_add(part.left),
                        top: area.top.saturating_add(part.top),
                        width: part.width.min(area.width),
                        height: part.height.min(area.height),
                    });
                }
                Item::EndClip => area = outer_areas.pop().unwrap_or(window),
                item => placed_items.push(PlacedItem {
                    item,
                    area,
                    bounds: bounds(item, area, style),
                }),
            }
        }
    }

    placed_items
}

/// Самое дальнее место примитива от угла области: дальше точек кадра не бывает.
const FAR: f32 = 1e6;

fn bounds(item: &Item, area: PixelRect, style: &UiStyle) -> PixelRect {
    let Some((left, top, right, bottom)) = painted_bounds(item, style) else {
        return area;
    };
    let edge =
        |offset: usize, length: usize, at: f32| offset + (at.clamp(0.0, FAR) as usize).min(length);
    let (left, right) = (
        edge(area.left, area.width, left.floor()),
        edge(area.left, area.width, right.ceil()),
    );
    let (top, bottom) = (
        edge(area.top, area.height, top.floor()),
        edge(area.top, area.height, bottom.ceil()),
    );

    PixelRect {
        left,
        top,
        width: right.saturating_sub(left),
        height: bottom.saturating_sub(top),
    }
}

/// Куда рисует примитив: левый, верхний, правый и нижний край от угла области. `None` - вся
/// область.
fn painted_bounds(item: &Item, style: &UiStyle) -> Option<(f32, f32, f32, f32)> {
    let ui = style.scale.ui;
    let from_corner = |(left, top): (f32, f32), (width, height): (usize, usize)| {
        (left, top, left + width as f32, top + height as f32)
    };

    Some(match *item {
        Item::Fill {
            edges, top, height, ..
        } => (
            edges.0.round(),
            top as f32,
            edges.1.round(),
            top as f32 + height as f32,
        ),
        Item::Round {
            edges, top, height, ..
        } => (edges.0, top as f32, edges.1, top as f32 + height as f32),
        Item::FillAlpha {
            edges, top, height, ..
        }
        | Item::Pill {
            edges, top, height, ..
        } => (
            edges.0 as f32,
            top as f32,
            edges.1 as f32,
            (top + height) as f32,
        ),
        Item::Fillet {
            center: (x, y),
            radius,
            corner_direction: (toward_x, toward_y),
            ..
        } => {
            let (corner_x, corner_y) = (x + toward_x * radius, y + toward_y * radius);

            (
                x.min(corner_x),
                y.min(corner_y),
                x.max(corner_x),
                y.max(corner_y),
            )
        }
        Item::Ring {
            center: (x, y),
            radius,
            thick,
            ..
        } => {
            let outer_radius = radius + thick;

            (
                x - outer_radius,
                y - outer_radius,
                x + outer_radius,
                y + outer_radius,
            )
        }
        Item::Squiggle { edges, bottom, .. } => {
            let height = super::canvas::squiggle_height(ui);

            (
                edges.0.round(),
                bottom as f32 - height as f32,
                edges.1.round(),
                bottom as f32,
            )
        }
        Item::Text {
            ref line,
            at: (left, top),
            ..
        } => {
            let (ink, baseline) = (line.layout.ink, top as f32 + line.baseline());

            (
                left - ink.left,
                baseline - ink.ascent,
                left + line.width() + ink.right,
                baseline + ink.descent,
            )
        }
        Item::Icon {
            size,
            at: (left, top),
            ..
        } => {
            let side = size.side(ui);

            from_corner((left.round(), top as f32), (side, side))
        }
        Item::Shadow {
            edges,
            top,
            height,
            shape,
        } => {
            let (offset, blur) = shape.shadow_reach(ui);

            (
                edges.0 - blur,
                top as f32 - blur,
                edges.1 + blur,
                top as f32 + height as f32 + offset + blur,
            )
        }
        Item::Picture {
            ref pixels,
            width,
            at,
        } => {
            let height = pixels.len().checked_div(width).unwrap_or(0);

            from_corner((at.0 as f32, at.1 as f32), (width, height))
        }
        Item::Page {
            ref picture,
            rows,
            at,
        } => from_corner((at.0 as f32, at.1 as f32), (picture.width, rows)),
        Item::ScaledPicture { size, at, .. } => from_corner((at.0 as f32, at.1 as f32), size),
        Item::ZoomedPicture { room, .. } => from_corner((0.0, 0.0), room),
        Item::Scrim(_) | Item::BeginClip(..) | Item::EndClip => return None,
    })
}

impl PlacedItem<'_> {
    /// Прямоугольник кадра, в котором примитив закрашивает каждую точку: нарисованного раньше под
    /// ним не видно.
    pub(super) fn opaque_rect(&self) -> Option<PixelRect> {
        match *self.item {
            Item::Fill { .. } => Some(self.bounds),
            // Без строк, которые задевают скругления, и без сглаженных краёв.
            Item::Round {
                edges: (left, right),
                top,
                height,
                radius,
                ..
            } => {
                let inset = radius.ceil() as i32 + 1;
                let rows = (top + inset).max(0)..top + height as i32 - inset;
                let columns =
                    (left.ceil() + 1.0).max(0.0) as usize..(right - 1.0).max(0.0) as usize;
                let solid = PixelRect {
                    left: self.area.left + columns.start,
                    top: self.area.top + rows.start as usize,
                    width: columns.len(),
                    height: rows.len(),
                };

                Some(self.area.intersection(solid))
            }
            _ => None,
        }
    }

    /// Отпечаток: у примитивов, которые рисуют в кадре одно и то же, он один. Строки и картинки
    /// сравниваются по указателю, поэтому списки сравниваемых кадров должны быть живы оба.
    pub(super) fn fingerprint(&self) -> u64 {
        let mut out = Fingerprint(0);
        let PixelRect {
            left,
            top,
            width,
            height,
        } = self.area;
        (left, top, width, height).hash(&mut out);
        discriminant(self.item).hash(&mut out);
        let mut floats = |values: &[f32]| {
            for value in values {
                value.to_bits().hash(&mut out);
            }
        };
        match *self.item {
            Item::BeginClip(..) | Item::EndClip | Item::Scrim(None) => {}
            Item::Fill {
                edges,
                top,
                height,
                color,
            } => {
                floats(&[edges.0, edges.1]);
                (top, height, color).hash(&mut out);
            }
            Item::FillAlpha {
                edges,
                top,
                height,
                color,
                alpha,
            }
            | Item::Pill {
                edges,
                top,
                height,
                color,
                alpha,
            } => (edges, top, height, color, alpha).hash(&mut out),
            Item::Round {
                edges,
                top,
                height,
                radius,
                color,
            } => {
                floats(&[edges.0, edges.1, radius]);
                (top, height, color).hash(&mut out);
            }
            Item::Fillet {
                center,
                radius,
                corner_direction,
                color,
            } => {
                floats(&[
                    center.0,
                    center.1,
                    radius,
                    corner_direction.0,
                    corner_direction.1,
                ]);
                color.hash(&mut out);
            }
            Item::Ring {
                center,
                radius,
                thick,
                from,
                sweep,
                color,
            } => {
                floats(&[center.0, center.1, radius, thick, from, sweep]);
                color.hash(&mut out);
            }
            Item::Squiggle {
                edges,
                bottom,
                color,
            } => {
                floats(&[edges.0, edges.1]);
                (bottom, color).hash(&mut out);
            }
            Item::Text {
                ref line,
                at,
                color,
                font_style,
                ref tint,
            } => {
                floats(&[at.0]);
                (Arc::as_ptr(line).addr(), at.1, color, font_style).hash(&mut out);
                if let Some(tint) = tint {
                    tint.base.hash(&mut out);
                    // Только участки разложенного текста: строка файла бывает в сотни раз длиннее.
                    let end = tint.base + line.text().len();
                    let first =
                        (tint.spans).partition_point(|&(_, end, _)| end as usize <= tint.base);
                    let spans = tint.spans[first..].iter();
                    for (start, end, kind) in spans.take_while(|span| (span.0 as usize) < end) {
                        (start, end, kind.index()).hash(&mut out);
                    }
                }
            }
            Item::Icon {
                icon,
                size,
                at,
                color,
            } => {
                floats(&[at.0]);
                (icon, size, at.1, color).hash(&mut out);
            }
            Item::Shadow {
                edges,
                top,
                height,
                shape,
            } => {
                floats(&[edges.0, edges.1]);
                (top, height, discriminant(&shape)).hash(&mut out);
            }
            Item::Scrim(Some((hole, shape))) => {
                floats(&[hole.left, hole.width]);
                (hole.top, hole.height, discriminant(&shape)).hash(&mut out);
            }
            Item::Picture {
                ref pixels,
                width,
                at,
            } => {
                // Точки готовятся к каждому кадру заново, поэтому сравниваются они сами, а не их
                // место в памяти.
                (width, at).hash(&mut out);
                for pair in pixels.chunks(2) {
                    let low = pair.get(1).copied().unwrap_or_default();
                    out.write_u64(u64::from(pair[0]) << 32 | u64::from(low));
                }
            }
            Item::Page {
                ref picture,
                rows,
                at,
            } => (Arc::as_ptr(picture).addr(), rows, at).hash(&mut out),
            Item::ZoomedPicture {
                ref picture,
                zoom,
                frame,
                room,
            } => {
                floats(&[zoom.scale]);
                let center = (zoom.center.0.to_bits(), zoom.center.1.to_bits());
                (Arc::as_ptr(picture).addr(), center, frame, room).hash(&mut out);
            }
            Item::ScaledPicture {
                ref picture,
                size,
                at,
            } => (Arc::as_ptr(picture).addr(), size, at).hash(&mut out),
        }

        out.finish()
    }
}

/// Быстрый отпечаток: по умножению на слово. Стойкость к подбору не нужна, а примитивов в кадре
/// тысячи.
#[derive(Default)]
pub(in crate::draw) struct Fingerprint(u64);

impl Hasher for Fingerprint {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 29)
    }

    fn write(&mut self, bytes: &[u8]) {
        for part in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..part.len()].copy_from_slice(part);
            self.write_u64(u64::from_le_bytes(word));
        }
    }

    fn write_u64(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn write_u32(&mut self, word: u32) {
        self.write_u64(word.into());
    }

    fn write_usize(&mut self, word: usize) {
        self.write_u64(word as u64);
    }

    fn write_u8(&mut self, word: u8) {
        self.write_u64(word.into());
    }
}
