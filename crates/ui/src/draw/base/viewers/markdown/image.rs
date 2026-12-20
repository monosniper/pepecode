//! Картинка в предпросмотре Markdown: растр, вписанный по ширине документа не крупнее
//! натурального размера, или заглушка со значком и подписью, как пустое место под картинку в
//! браузере, когда файла нет, он не читается или адрес в сети.

use std::sync::Arc;

use crate::picture::Picture;

/// Заглушка: высота, поля, промежуток после значка, радиус - при масштабе 1.
pub(crate) const STAND: f32 = 36.0;
pub(crate) const STAND_PAD: f32 = 12.0;
pub(crate) const STAND_GAP: f32 = 8.0;
pub(crate) const STAND_RADIUS: f32 = 6.0;

/// Растры картинок, уменьшенные до их места в документе на фоне: картинка, ширина, высота и
/// цвет фона. Живут между раскладками: правка текста не уменьшает картинки заново.
#[derive(Default)]
pub(crate) struct ScaledImages(Vec<(Arc<Picture>, Key, Vec<u32>)>);

/// Ширина, высота и цвет фона уменьшенного растра.
pub(crate) type Key = (usize, usize, u32);

impl ScaledImages {
    pub(crate) fn get(&mut self, picture: &Arc<Picture>, key: Key) -> &[u32] {
        let same = |(known, ..): &(Arc<Picture>, _, _)| Arc::ptr_eq(known, picture);
        if let Some(at) = (self.0.iter()).position(|entry| same(entry) && entry.1 == key) {
            return &self.0[at].2;
        }
        self.0.retain(|entry| !same(entry));
        let pixels = crate::picture::shrink(picture, (key.0, key.1));
        let blended = (pixels.into_iter())
            .map(|pixel| crate::draw::base::blend(key.2, pixel & 0xff_ffff, pixel >> 24))
            .collect();
        self.0.push((Arc::clone(picture), key, blended));

        self.0.last().map_or(&[], |entry| &entry.2)
    }
}
