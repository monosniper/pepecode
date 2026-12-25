//! Картинка вкладки просмотра, нарисованная в масштабе. Её буфер и таблица колонок хранятся между
//! кадрами.

use std::{
    ops::Range,
    sync::{Arc, Weak},
};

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
    /// Для каждой колонки области - какие колонки картинки в ней показать.
    columns: Option<(ColumnsKey, Vec<Option<Range<usize>>>)>,
}

impl ZoomedImage {
    /// Забывает нарисованное: картинка сменилась, и область рисуется заново.
    pub(crate) fn reset(&mut self) {
        (self.key, self.columns) = (None, None);
    }

    /// Рисует картинку `image` в область размера `area` на подложке цвета `inset`: в увеличенной
    /// точка берёт ближайший пиксель, в уменьшенной - среднее всех пикселей, которые в неё попали. Картинка и её размер не должны быть пустыми.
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
                let columns = (0..area.0).map(|x| covered_pixels(left, x, step, size.0));
                self.columns = Some((columns_key, columns.collect()));
            }
            let columns = self
                .columns
                .as_ref()
                .map_or(&[][..], |(_, columns)| columns);
            for (y, row) in pixels.chunks_exact_mut(area.0).enumerate() {
                let Some(rows) = covered_pixels(top, y, step, size.1) else {
                    continue;
                };
                let source_rows = &frame_pixels[rows.start * size.0..rows.end * size.0];
                for (target, columns) in row.iter_mut().zip(columns) {
                    if let Some(columns) = columns {
                        let pixel = average(source_rows, size.0, columns.clone());
                        *target = blend(inset, pixel & 0xff_ffff, pixel >> 24);
                    }
                }
            }
        }

        &self.pixels
    }
}

/// Пиксели картинки размера `size`, которые попадают в точку `index` области, начатой с `start`,
/// при шаге `step` пикселей на точку; хотя бы один - ближайший к середине точки.
fn covered_pixels(start: f64, index: usize, step: f64, size: usize) -> Option<Range<usize>> {
    let middle = start + (index as f64 + 0.5) * step;
    if middle < 0.0 || middle >= size as f64 {
        return None;
    }
    if step <= 1.0 {
        return Some(middle as usize..middle as usize + 1);
    }
    let first = (start + index as f64 * step).max(0.0) as usize;
    let end = ((start + (index + 1) as f64 * step).min(size as f64) as usize).max(first + 1);

    Some(first..end)
}

/// Средний цвет 0xAARRGGBB пикселей `columns` в рядах `rows` шириной `width`; цвет каждого
/// пикселя весит по его непрозрачности.
fn average(rows: &[u32], width: usize, columns: Range<usize>) -> u32 {
    if rows.len() == width && columns.len() == 1 {
        return rows[columns.start];
    }
    let (mut alpha, mut red, mut green, mut blue, mut count) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for row in rows.chunks_exact(width) {
        for &pixel in &row[columns.clone()] {
            let pixel_alpha = u64::from(pixel >> 24);
            alpha += pixel_alpha;
            red += pixel_alpha * u64::from(pixel >> 16 & 0xff);
            green += pixel_alpha * u64::from(pixel >> 8 & 0xff);
            blue += pixel_alpha * u64::from(pixel & 0xff);
            count += 1;
        }
    }
    if alpha == 0 {
        return 0;
    }
    let channel = |sum: u64| (sum / alpha) as u32;

    ((alpha / count) as u32) << 24 | channel(red) << 16 | channel(green) << 8 | channel(blue)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrunk_point_is_the_average_of_its_pixels() {
        let (white, black) = (0xffff_ffff, 0xff00_0000);
        assert_eq!(average(&[white, black, black, white], 2, 0..2), 0xff7f_7f7f);
    }

    #[test]
    fn transparent_pixels_do_not_darken_the_average() {
        assert_eq!(average(&[0xffff_0000, 0x0000_0000], 2, 0..2), 0x7fff_0000);
    }

    #[test]
    fn shrinking_takes_every_pixel_and_enlarging_one() {
        assert_eq!(covered_pixels(0.0, 1, 1.1, 100), Some(1..2));
        assert_eq!(covered_pixels(0.0, 3, 2.5, 100), Some(7..10));
        assert_eq!(covered_pixels(0.0, 2, 0.5, 100), Some(1..2));
        assert_eq!(covered_pixels(0.0, 50, 2.5, 100), None);
    }
}
