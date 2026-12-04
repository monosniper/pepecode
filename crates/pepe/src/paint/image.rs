//! Картинка во вкладке: масштаб, сдвиг и кнопки масштаба внизу справа.

use std::sync::{Arc, Weak};

use super::{Canvas, Hover, Painter, Rect, blend, line_height};
use crate::picture::Picture;

/// Кнопки масштаба по порядку: мельче, вписать или 100%, крупнее.
pub const ZOOM_BUTTONS: usize = 3;

/// Масштаб картинки и её точка (в пикселях картинки), стоящая в середине области.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    pub scale: f32,
    pub center: (f64, f64),
}

/// Ключ нарисованной области: её размер, масштаб, середина и кадр анимации.
type Key = ((usize, usize), u32, (u64, u64), usize);

/// Ключ таблицы колонок: ширина области и картинки, масштаб и середина по горизонтали.
type ColumnsKey = (usize, usize, u32, u64);

/// Нарисованная область картинки. Буфер и таблица колонок живут между кадрами анимации: смена
/// кадра перерисовывает пиксели в тот же буфер.
#[derive(Default)]
pub(super) struct Scaled {
    /// Картинка, нарисованная в `pixels`; закрытая вкладка её отпускает.
    of: Weak<Picture>,
    key: Option<Key>,
    pixels: Vec<u32>,
    /// Колонка картинки для каждой колонки области.
    columns: Option<(ColumnsKey, Vec<Option<usize>>)>,
}

impl Scaled {
    /// Картинка сменилась: область рисуется заново.
    pub(super) fn reset(&mut self) {
        (self.key, self.columns) = (None, None);
    }
}

/// Масштаб, при котором картинка `size` вписана в область `room` целиком, не крупнее 100%.
pub fn fit_zoom(size: (usize, usize), room: (usize, usize)) -> f32 {
    let (fitted, _) = crate::picture::fit(size, room);

    fitted as f32 / size.0.max(1) as f32
}

/// Какая картинка и как рисуется в этом кадре.
#[derive(Clone, Copy)]
pub struct Shot<'a> {
    pub picture: &'a Arc<Picture>,
    pub zoom: Zoom,
    /// Кадр анимации.
    pub frame: usize,
    /// Картинка - кадр видео: поверх неё кнопка проигрывания.
    pub video: bool,
}

impl Painter {
    /// Середина и радиус кнопки проигрывания в области `room`.
    fn play_place(scale: f32, room: (usize, usize)) -> ((f32, f32), f32) {
        ((room.0 as f32 / 2.0, room.1 as f32 / 2.0), 32.0 * scale)
    }

    /// Указатель на кнопке проигрывания видео в области `room`.
    pub fn play_at(point: (f64, f64), scale: f32, room: (usize, usize)) -> bool {
        let ((x, y), radius) = Self::play_place(scale, room);
        let (dx, dy) = (point.0 as f32 - x, point.1 as f32 - y);

        dx.hypot(dy) <= radius
    }

    /// Кнопки масштаба в области шириной `width` и высотой текста `height`.
    fn zoom_places(&mut self, scale: f32, (width, height): (usize, usize)) -> [Rect; ZOOM_BUTTONS] {
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let sizes = [3.0, 7.0, 3.0].map(|cells| cells * cell);
        let total: f32 = sizes.iter().sum();
        let mut left = width as f32 - total - 2.0 * cell;
        let top = height as i32 - (line * 2) as i32;
        sizes.map(|size| {
            let place = Rect {
                left,
                top,
                width: size,
                height: line + line / 2,
            };
            left += size;
            place
        })
    }

    /// Кнопка масштаба под точкой `point` области шириной `width` и высотой текста `height`.
    pub fn zoom_button(
        &mut self,
        point: (f64, f64),
        scale: f32,
        room: (usize, usize),
    ) -> Option<usize> {
        let places = self.zoom_places(scale, room);

        places.iter().position(|place| place.contains(point))
    }

    /// Рисует картинку в области высотой `height` по `shot` ближайшим пикселем, и кнопки
    /// масштаба.
    pub(super) fn image(&mut self, canvas: &mut Canvas, scale: f32, height: usize, shot: Shot) {
        let picture = shot.picture;
        let drawn = Arc::downgrade(picture);
        if !self.scaled.of.ptr_eq(&drawn) {
            self.scaled.reset();
            self.scaled.of = drawn;
        }
        let theme = self.theme;
        let room = (canvas.area.width, height);
        let size = (picture.width, picture.height);
        if room.0 == 0 || height == 0 || size.0 == 0 || size.1 == 0 {
            return;
        }
        let zoom = shot.zoom;
        let frame = shot.frame.min(picture.frames.len().saturating_sub(1));
        let shown = match frame {
            0 => &picture.pixels,
            _ => &picture.frames[frame].0,
        };
        let center = (zoom.center.0.to_bits(), zoom.center.1.to_bits());
        let key = (room, zoom.scale.to_bits(), center, frame);
        let scaled = &mut self.scaled;
        if scaled.key != Some(key) {
            scaled.key = Some(key);
            let pixels = &mut scaled.pixels;
            pixels.clear();
            pixels.resize(room.0 * room.1, theme.background);
            let step = 1.0 / f64::from(zoom.scale);
            let left = zoom.center.0 - room.0 as f64 / 2.0 * step;
            let top = zoom.center.1 - room.1 as f64 / 2.0 * step;
            let wanted = (room.0, size.0, zoom.scale.to_bits(), center.0);
            if scaled
                .columns
                .as_ref()
                .is_none_or(|(known, _)| *known != wanted)
            {
                let columns = (0..room.0).map(|x| {
                    let source = left + (x as f64 + 0.5) * step;
                    (source >= 0.0 && source < size.0 as f64).then_some(source as usize)
                });
                scaled.columns = Some((wanted, columns.collect()));
            }
            let columns = scaled
                .columns
                .as_ref()
                .map_or(&[][..], |(_, columns)| columns);
            for (y, row) in pixels.chunks_exact_mut(room.0).enumerate() {
                let source = top + (y as f64 + 0.5) * step;
                if source < 0.0 || source >= size.1 as f64 {
                    continue;
                }
                let line = &shown[source as usize * size.0..][..size.0];
                for (target, column) in row.iter_mut().zip(columns) {
                    if let Some(column) = column {
                        let pixel = line[*column];
                        *target = blend(theme.background, pixel & 0xff_ffff, pixel >> 24);
                    }
                }
            }
        }
        canvas.blit((&self.scaled.pixels, room.0), room.1, 0, 0);
        // Кнопка проигрывания видео: круг с треугольником посередине.
        if shot.video {
            let ((x, y), radius) = Self::play_place(scale, room);
            let lit = self.hover == Hover::Play;
            let fill = if lit { 0x000000 } else { 0x202020 };
            let edge = (x - radius - 1.0, x + radius + 1.0);
            let top = (y - radius) as i32;
            canvas.round(
                edge,
                top - 1,
                (2.0 * radius) as usize + 2,
                radius + 1.0,
                0xffffff,
            );
            canvas.round(
                (x - radius, x + radius),
                top,
                (2.0 * radius) as usize,
                radius,
                fill,
            );
            let (half, left) = (radius * 0.45, x - radius * 0.3);
            for row in 0..(2.0 * half) as i32 {
                let off = (row as f32 - half).abs();
                let length = radius * 0.85 * (1.0 - off / half);
                canvas.fill(left, left + length, (y - half) as i32 + row, 1, 0xffffff);
            }
        }
        // Кнопки масштаба: мельче, проценты, крупнее.
        let percent = format!("{:.0}%", zoom.scale * 100.0);
        let labels = ["−", percent.as_str(), "+"];
        let places = self.zoom_places(scale, room);
        let (first, last) = (places[0], places[ZOOM_BUTTONS - 1]);
        let line = line_height(scale);
        let radius = 5.0 * scale;
        let edges = (first.left, last.right());
        canvas.round(
            (edges.0 - 1.0, edges.1 + 1.0),
            first.top - 1,
            first.height + 2,
            radius + 1.0,
            theme.dim,
        );
        canvas.round(edges, first.top, first.height, radius, theme.chrome);
        for (index, place) in places.into_iter().enumerate() {
            let Rect {
                left,
                top,
                width,
                height,
            } = place;
            if self.hover == Hover::Zoom(index) {
                let fill = blend(theme.chrome, theme.selection, super::HOVER_BUTTON);
                canvas.round(
                    (left + 2.0, left + width - 2.0),
                    top + 2,
                    height.saturating_sub(4),
                    3.0 * scale,
                    fill,
                );
            }
            let text_width = self.measure(labels[index], scale);
            let x = left + (width - text_width) / 2.0;
            let y = top + (height - line) as i32 / 2;
            self.write(canvas, scale, labels[index], (x, y), theme.text);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn zoom_buttons_and_play_are_hit_where_they_are_drawn() {
        let mut painter = Painter::new();
        let room = (800, 500);
        let places = painter.zoom_places(1.0, room);
        for (index, place) in places.iter().enumerate() {
            let middle = (
                f64::from(place.left + place.width / 2.0),
                f64::from(place.top) + place.height as f64 / 2.0,
            );
            assert_eq!(painter.zoom_button(middle, 1.0, room), Some(index));
        }
        assert_eq!(painter.zoom_button((10.0, 10.0), 1.0, room), None);
        // Кнопка проигрывания - кругом посередине.
        assert!(Painter::play_at((400.0, 250.0), 1.0, room));
        assert!(Painter::play_at((420.0, 250.0), 1.0, room));
        assert!(!Painter::play_at((440.0, 280.0), 1.0, room));
    }

    #[test]
    fn picture_is_drawn_at_its_zoom_around_the_center() {
        let mut painter = Painter::new();
        // 2x1: красный и полупрозрачный синий.
        let picture = crate::picture::Picture {
            width: 2,
            height: 1,
            pixels: vec![0xffff_0000, 0x8000_00ff],
            frames: Vec::new(),
        };
        let picture = Arc::new(picture);
        // Масштаб 100: в области 400x200 картинка 200x100 по центру, кнопки - внизу справа.
        let shot = Shot {
            picture: &picture,
            zoom: Zoom {
                scale: 100.0,
                center: (1.0, 0.5),
            },
            frame: 0,
            video: false,
        };
        let mut pixels = vec![0; 400 * 200];
        let mut canvas = crate::paint::tests::whole(&mut pixels, 400);
        painter.image(&mut canvas, 1.0, 200, shot);
        let background = painter.theme.background;
        assert_eq!(pixels[100 * 400 + 150], 0xff0000);
        assert_eq!(pixels[100 * 400 + 250], blend(background, 0x0000ff, 0x80));
        assert_eq!(pixels[100 * 400 + 20], background);
        // Другая картинка с тем же видом рисуется заново.
        let green = Arc::new(crate::picture::Picture {
            width: 2,
            height: 1,
            pixels: vec![0xff00_ff00; 2],
            frames: Vec::new(),
        });
        let mut canvas = crate::paint::tests::whole(&mut pixels, 400);
        painter.image(
            &mut canvas,
            1.0,
            200,
            Shot {
                picture: &green,
                ..shot
            },
        );
        assert_eq!(pixels[100 * 400 + 150], 0x00ff00);
        assert_eq!(fit_zoom((200, 100), (100, 100)), 0.5);
        assert_eq!(fit_zoom((20, 10), (100, 100)), 1.0);
    }
}
