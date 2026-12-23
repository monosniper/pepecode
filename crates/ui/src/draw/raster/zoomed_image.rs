//! Картинка вкладки просмотра, нарисованная в масштабе. Её буфер и таблица колонок хранятся между
//! кадрами.

use std::sync::{Arc, Weak};

use crate::{
    draw::{canvas::blend, parts::ImageView},
    picture::Picture,
};

/// От чего зависит нарисованная область: её размер, масштаб, середина, кадр анимации и цвет
/// подложки.
type Key = ((usize, usize), u32, (u64, u64), usize, u32);

/// От чего зависит таблица колонок: ширина области и картинки, масштаб и середина по горизонтали.
type ColumnsKey = (usize, usize, u32, u64);

/// Нарисованная область картинки. При смене кадра анимации пиксели перерисовываются в тот же буфер.
#[derive(Default)]
pub(crate) struct ZoomedImage {
    /// Картинка, нарисованная в `pixels`. Когда вкладку закрывают, картинка освобождается: ссылка
    /// на неё слабая.
    source: Weak<Picture>,
    key: Option<Key>,
    pixels: Vec<u32>,
    /// Для каждой колонки области - какую колонку картинки в ней показать.
    columns: Option<(ColumnsKey, Vec<Option<usize>>)>,
}

impl ZoomedImage {
    /// Забывает нарисованное: картинка сменилась, и область рисуется заново.
    pub(crate) fn reset(&mut self) {
        (self.key, self.columns) = (None, None);
    }

    /// Рисует картинку `image` в область размера `area` по ближайшему пикселю, на подложке цвета
    /// `inset`. Картинка и её размер не должны быть пустыми.
    pub(crate) fn render(&mut self, image: ImageView, area: (usize, usize), inset: u32) -> &[u32] {
        let picture = image.picture;
        let source = Arc::downgrade(picture);
        if !self.source.ptr_eq(&source) {
            self.reset();
            self.source = source;
        }
        let size = (picture.width, picture.height);
        let zoom = image.zoom;
        let frame = image.frame.min(picture.frames.len().saturating_sub(1));
        let frame_pixels = match frame {
            0 => &picture.pixels,
            _ => &picture.frames[frame].0,
        };
        let center = (zoom.center.0.to_bits(), zoom.center.1.to_bits());
        let key = (area, zoom.scale.to_bits(), center, frame, inset);
        if self.key != Some(key) {
            self.key = Some(key);
            let pixels = &mut self.pixels;
            pixels.clear();
            pixels.resize(area.0 * area.1, inset);
            let step = 1.0 / f64::from(zoom.scale);
            let left = zoom.center.0 - area.0 as f64 / 2.0 * step;
            let top = zoom.center.1 - area.1 as f64 / 2.0 * step;
            let columns_key = (area.0, size.0, zoom.scale.to_bits(), center.0);
            if self
                .columns
                .as_ref()
                .is_none_or(|(cached_key, _)| *cached_key != columns_key)
            {
                let columns = (0..area.0).map(|x| {
                    let source_x = left + (x as f64 + 0.5) * step;
                    (source_x >= 0.0 && source_x < size.0 as f64).then_some(source_x as usize)
                });
                self.columns = Some((columns_key, columns.collect()));
            }
            let columns = self
                .columns
                .as_ref()
                .map_or(&[][..], |(_, columns)| columns);
            for (y, row) in pixels.chunks_exact_mut(area.0).enumerate() {
                let source_y = top + (y as f64 + 0.5) * step;
                if source_y < 0.0 || source_y >= size.1 as f64 {
                    continue;
                }
                let source_row = &frame_pixels[source_y as usize * size.0..][..size.0];
                for (target, column) in row.iter_mut().zip(columns) {
                    if let Some(column) = column {
                        let pixel = source_row[*column];
                        *target = blend(inset, pixel & 0xff_ffff, pixel >> 24);
                    }
                }
            }
        }

        &self.pixels
    }
}
