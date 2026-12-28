//! Кэш картинок предпросмотра Markdown, уменьшенных до их места в документе.

use std::{
    ops::Range,
    sync::{Arc, Weak},
};

use crate::picture::{Picture, shrink_rows};

/// Сколько уменьшенных растров хранится у одной картинки: она бывает в документе в разных местах и
/// в двух панелях.
const MAX_SIZES: usize = 4;

/// Уменьшенные картинки. Хранятся между раскладками документа, поэтому при правке текста картинки
/// не уменьшаются заново. Чем позже растр понадобился, тем он ближе к концу.
#[derive(Default)]
pub(crate) struct ScaledImages(Vec<ScaledImage>);

struct ScaledImage {
    /// Ссылка слабая: картинку держит документ, и вместе с ним она освобождается.
    source: Weak<Picture>,
    key: Key,
    /// Готовые строки растра и их точки.
    rows: Range<usize>,
    pixels: Vec<u32>,
}

/// Сколько строк готовится выше и ниже видимых. Высокая картинка готовится частями: целиком её
/// растр может быть во много раз больше исходного.
const ROWS_AROUND: usize = 1024;

/// Ширина, высота и цвет фона уменьшенного растра.
pub(crate) type Key = (usize, usize, u32);

impl ScaledImages {
    /// Точки растра и номер их первой строки; строки `visible_rows` среди них есть.
    pub(crate) fn get(
        &mut self,
        picture: &Arc<Picture>,
        key: Key,
        visible_rows: Range<usize>,
    ) -> (&[u32], usize) {
        self.0.retain(|image| image.source.strong_count() > 0);
        let source = Arc::downgrade(picture);
        let is_same = |image: &ScaledImage| image.source.ptr_eq(&source);
        let has_visible_rows = |image: &ScaledImage| {
            image.rows.start <= visible_rows.start && visible_rows.end <= image.rows.end
        };
        let cached_index = (self.0.iter())
            .position(|image| image.key == key && is_same(image) && has_visible_rows(image));
        let image = match cached_index {
            Some(index) => self.0.remove(index),
            None => {
                let first = visible_rows.start.saturating_sub(ROWS_AROUND);
                let rows = first..(visible_rows.end + ROWS_AROUND).min(key.1);
                if self.0.iter().filter(|image| is_same(image)).count() >= MAX_SIZES
                    && let Some(oldest) = self.0.iter().position(is_same)
                {
                    self.0.remove(oldest);
                }
                let pixels = shrink_rows(picture, (key.0, key.1), rows.clone());
                let blended = (pixels.into_iter())
                    .map(|pixel| crate::draw::canvas::blend(key.2, pixel & 0xff_ffff, pixel >> 24))
                    .collect();

                ScaledImage {
                    source,
                    key,
                    rows,
                    pixels: blended,
                }
            }
        };
        self.0.push(image);

        (self.0.last()).map_or((&[], 0), |image| (&image.pixels, image.rows.start))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Arc<Picture> {
        Arc::new(Picture {
            width: 8,
            height: 8,
            pixels: vec![0xffff_ffff; 64],
            frames: Vec::new(),
        })
    }

    #[test]
    fn closed_picture_is_released() {
        let mut images = ScaledImages::default();
        let old = picture();
        let released = Arc::downgrade(&old);
        images.get(&old, (4, 4, 0), 0..4);
        drop(old);
        assert!(released.upgrade().is_none());
        images.get(&picture(), (4, 4, 0), 0..4);
        assert_eq!(images.0.len(), 1);
    }

    /// Два вида одной картинки, прокрученные далеко друг от друга, не вытесняют строки друг друга.
    #[test]
    fn distant_views_of_a_picture_are_both_kept() {
        let (mut images, picture) = (ScaledImages::default(), picture());
        let views = [0..10, 9_000..9_010];
        let mut addresses = || {
            views
                .clone()
                .map(|rows| images.get(&picture, (2, 10_000, 0), rows).0.as_ptr())
        };
        assert_eq!(addresses(), addresses());
    }

    /// Готовятся только строки вокруг видимых; прокрутка дальше готовит другие, и точки у них те же,
    /// что у растра целиком.
    #[test]
    fn tall_picture_is_prepared_around_its_visible_rows() {
        let picture = Arc::new(Picture {
            width: 1,
            height: 300,
            pixels: (0..300).map(|row| 0xff00_0000 | row).collect(),
            frames: Vec::new(),
        });
        let (mut images, height) = (ScaledImages::default(), 30_000);
        let full_picture = crate::picture::shrink(&picture, (2, height));
        for visible_rows in [0..100, 900..1000, 15_000..15_100, 29_900..30_000] {
            let (pixels, first) = images.get(&picture, (2, height, 0), visible_rows.clone());
            let rows = pixels.len() / 2;
            assert!(
                rows <= visible_rows.len() + 2 * ROWS_AROUND,
                "{visible_rows:?}: строк {rows}"
            );
            assert!(first <= visible_rows.start && visible_rows.end <= first + rows);
            let expected = full_picture[2 * first..][..pixels.len()].iter();
            assert!(
                pixels.iter().eq(expected
                    .map(|pixel| pixel & 0xff_ffff)
                    .collect::<Vec<_>>()
                    .iter())
            );
        }
        assert_eq!(images.0.len(), 3, "0..100 и 900..1000 готовятся вместе");
    }

    #[test]
    fn picture_keeps_several_sizes_and_forgets_the_least_used() {
        let (mut images, picture) = (ScaledImages::default(), picture());
        let mut place = |side| images.get(&picture, (side, side, 0), 0..side).0.as_ptr();
        let sides: Vec<usize> = (1..=MAX_SIZES).collect();
        let places: Vec<_> = sides.iter().map(|&side| place(side)).collect();
        for (&side, &expected) in sides.iter().zip(&places) {
            assert_eq!(place(side), expected, "растр {side} не считается заново");
        }
        place(MAX_SIZES + 1);
        assert_eq!(images.0.len(), MAX_SIZES);
        assert!(images.0.iter().all(|image| image.key.0 != sides[0]));
    }
}
