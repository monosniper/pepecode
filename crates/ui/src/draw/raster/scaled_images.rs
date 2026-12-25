//! Кэш картинок предпросмотра Markdown, уменьшенных до их места в документе.

use std::sync::{Arc, Weak};

use crate::picture::Picture;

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
    pixels: Vec<u32>,
}

/// Ширина, высота и цвет фона уменьшенного растра.
pub(crate) type Key = (usize, usize, u32);

impl ScaledImages {
    pub(crate) fn get(&mut self, picture: &Arc<Picture>, key: Key) -> &[u32] {
        self.0.retain(|image| image.source.strong_count() > 0);
        let source = Arc::downgrade(picture);
        let is_same = |image: &ScaledImage| image.source.ptr_eq(&source);
        let cached_index = (self.0.iter()).position(|image| image.key == key && is_same(image));
        let image = match cached_index {
            Some(index) => self.0.remove(index),
            None => {
                if self.0.iter().filter(|image| is_same(image)).count() >= MAX_SIZES
                    && let Some(oldest) = self.0.iter().position(is_same)
                {
                    self.0.remove(oldest);
                }
                let pixels = crate::picture::shrink(picture, (key.0, key.1));
                let blended = (pixels.into_iter())
                    .map(|pixel| crate::draw::canvas::blend(key.2, pixel & 0xff_ffff, pixel >> 24))
                    .collect();

                ScaledImage {
                    source,
                    key,
                    pixels: blended,
                }
            }
        };
        self.0.push(image);

        self.0.last().map_or(&[], |image| &image.pixels)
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
        images.get(&old, (4, 4, 0));
        drop(old);
        assert!(released.upgrade().is_none());
        images.get(&picture(), (4, 4, 0));
        assert_eq!(images.0.len(), 1);
    }

    #[test]
    fn picture_keeps_several_sizes_and_forgets_the_least_used() {
        let (mut images, picture) = (ScaledImages::default(), picture());
        let mut place = |side| images.get(&picture, (side, side, 0)).as_ptr();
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
