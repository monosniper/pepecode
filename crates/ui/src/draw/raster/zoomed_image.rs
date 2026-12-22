//! Картинка вкладки просмотра в масштабе: буфер и таблица колонок живут между кадрами.

use std::sync::{Arc, Weak};

use crate::{
    draw::{canvas::blend, parts::ImageView},
    picture::Picture,
};

/// Ключ нарисованной области: её размер, масштаб, середина и кадр анимации.
type Key = ((usize, usize), u32, (u64, u64), usize);

/// Ключ таблицы колонок: ширина области и картинки, масштаб и середина по горизонтали.
type ColumnsKey = (usize, usize, u32, u64);

/// Нарисованная область картинки. Буфер и таблица колонок живут между кадрами анимации: смена
/// кадра перерисовывает пиксели в тот же буфер.
#[derive(Default)]
pub(crate) struct ZoomedImage {
    /// Картинка, нарисованная в `pixels`; закрытая вкладка её отпускает.
    source: Weak<Picture>,
    key: Option<Key>,
    pixels: Vec<u32>,
    /// Колонка картинки для каждой колонки области.
    columns: Option<(ColumnsKey, Vec<Option<usize>>)>,
}

impl ZoomedImage {
    /// Картинка сменилась: область рисуется заново.
    pub(crate) fn reset(&mut self) {
        (self.key, self.columns) = (None, None);
    }

    /// Точки области `room` с картинкой `shot` ближайшим пикселем на подложке `inset`; сама
    /// картинка и её размер - не пустые.
    pub(crate) fn render(&mut self, shot: ImageView, room: (usize, usize), inset: u32) -> &[u32] {
        let picture = shot.picture;
        let drawn = Arc::downgrade(picture);
        if !self.source.ptr_eq(&drawn) {
            self.reset();
            self.source = drawn;
        }
        let size = (picture.width, picture.height);
        let zoom = shot.zoom;
        let frame = shot.frame.min(picture.frames.len().saturating_sub(1));
        let shown = match frame {
            0 => &picture.pixels,
            _ => &picture.frames[frame].0,
        };
        let center = (zoom.center.0.to_bits(), zoom.center.1.to_bits());
        let key = (room, zoom.scale.to_bits(), center, frame);
        if self.key != Some(key) {
            self.key = Some(key);
            let pixels = &mut self.pixels;
            pixels.clear();
            pixels.resize(room.0 * room.1, inset);
            let step = 1.0 / f64::from(zoom.scale);
            let left = zoom.center.0 - room.0 as f64 / 2.0 * step;
            let top = zoom.center.1 - room.1 as f64 / 2.0 * step;
            let wanted = (room.0, size.0, zoom.scale.to_bits(), center.0);
            if self
                .columns
                .as_ref()
                .is_none_or(|(known, _)| *known != wanted)
            {
                let columns = (0..room.0).map(|x| {
                    let source = left + (x as f64 + 0.5) * step;
                    (source >= 0.0 && source < size.0 as f64).then_some(source as usize)
                });
                self.columns = Some((wanted, columns.collect()));
            }
            let columns = self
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
                        *target = blend(inset, pixel & 0xff_ffff, pixel >> 24);
                    }
                }
            }
        }

        &self.pixels
    }
}
