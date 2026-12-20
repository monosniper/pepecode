//! Плашка-подсказка (`Elevation::Chip`) и подсказка кнопки под указателем из карты кадра.

use super::{Canvas, float::Elevation};
use crate::draw::base::{Face, Painter, Rect, size};

/// Плашка-подсказка: высота, поля, промежуток между текстом и подписью.
pub(crate) const CHIP: f32 = 24.0;
pub(crate) const CHIP_PAD: f32 = 8.0;
pub(crate) const CHIP_GAP: f32 = 6.0;

impl Painter {
    /// Плашка-подсказка (`Elevation::Chip`) с левым верхним углом `at`: текст `text` начертанием
    /// `face` и приглушённая подпись `hint` через промежуток (пустая не рисуется).
    pub(crate) fn chip(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        at: (f32, i32),
        (face, text): (Face, &str),
        hint: &str,
    ) {
        let pad = CHIP_PAD * scale;
        let space = if hint.is_empty() {
            0.0
        } else {
            CHIP_GAP * scale
        };
        let wide =
            self.measure(face, text, scale) + space + self.measure(Face::Caption, hint, scale);
        let tall = size(CHIP, scale);
        let rect = Rect {
            left: at.0.round(),
            top: at.1,
            width: (wide + 2.0 * pad).round(),
            height: tall,
        };
        self.float(canvas, scale, rect, Elevation::Chip);
        let x = rect.left + pad;
        let at = (x, face.centered(rect.top, tall, scale));
        let wrote = self.write(canvas, scale, face, text, at, self.theme.text);
        let at = (
            x + wrote + space,
            Face::Caption.centered(rect.top, tall, scale),
        );
        self.write(canvas, scale, Face::Caption, hint, at, self.theme.dim);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chip_without_hint_is_as_wide_as_its_text() {
        let mut painter = Painter::new();
        let theme = painter.theme;
        let width = 300;
        let mut pixels = vec![theme.chrome; width * 40];
        let canvas = &mut crate::draw::base::tests::whole(&mut pixels, width);
        painter.chip(canvas, 1.0, (10.0, 8), (Face::Small, "1920 × 1080"), "");
        let text = painter.measure(Face::Small, "1920 × 1080", 1.0);
        let right = (10.0 + text + 2.0 * CHIP_PAD).round() as usize;
        let row = 20 * width;
        assert_eq!(pixels[row + right - 2], theme.raised);
        assert_ne!(pixels[row + right + 4], theme.raised);
    }
}
