//! Кэш картинок предпросмотра Markdown, уменьшенных до их места в документе.

use std::sync::Arc;

use crate::picture::Picture;

/// Уменьшенные картинки: сама картинка, размер с цветом фона и растр. Хранятся между раскладками
/// документа, поэтому при правке текста картинки не уменьшаются заново.
#[derive(Default)]
pub(crate) struct ScaledImages(Vec<(Arc<Picture>, Key, Vec<u32>)>);

/// Ширина, высота и цвет фона уменьшенного растра.
pub(crate) type Key = (usize, usize, u32);

impl ScaledImages {
    pub(crate) fn get(&mut self, picture: &Arc<Picture>, key: Key) -> &[u32] {
        let is_same = |(cached, ..): &(Arc<Picture>, _, _)| Arc::ptr_eq(cached, picture);
        if let Some(index) = (self.0.iter()).position(|entry| is_same(entry) && entry.1 == key) {
            return &self.0[index].2;
        }
        self.0.retain(|entry| !is_same(entry));
        let pixels = crate::picture::shrink(picture, (key.0, key.1));
        let blended = (pixels.into_iter())
            .map(|pixel| crate::draw::canvas::blend(key.2, pixel & 0xff_ffff, pixel >> 24))
            .collect();
        self.0.push((Arc::clone(picture), key, blended));

        self.0.last().map_or(&[], |entry| &entry.2)
    }
}
