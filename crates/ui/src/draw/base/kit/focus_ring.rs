//! Кольцо фокуса (`focus-ring`) вокруг элемента.

use super::Canvas;
use crate::draw::base::{Painter, Rect, size};

/// Кольцо фокуса от края элемента: зазор 1 и кольцо 2.
pub(crate) const FOCUS: f32 = 3.0;

impl Painter {
    /// Кольцо фокуса (`focus-ring`) вокруг места `rect` со скруглением `radius` в пикселях на
    /// поверхности `under`: зазор в пиксель цветом поверхности и кольцо `accent` в 2 пикселя.
    /// Рисуется до самого элемента: он ложится поверх.
    pub(crate) fn focus_ring(
        &self,
        canvas: &mut Canvas,
        scale: f32,
        rect: Rect,
        radius: f32,
        under: u32,
    ) {
        let ring = size(FOCUS, scale);
        let edges = (rect.left - ring as f32, rect.right() + ring as f32);
        let place = (rect.top - ring as i32, rect.height + 2 * ring);
        let gap = size(1.0, scale) as f32;
        let accent = self.theme.accent;
        canvas.ringed(
            edges,
            place,
            (radius + ring as f32, ring as f32 - gap),
            (accent, under),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_ring_is_accent_around_a_gap_of_the_surface() {
        let painter = Painter::new();
        let theme = painter.theme;
        let width = 100;
        let mut pixels = vec![0; width * 60];
        let rect = Rect {
            left: 20.0,
            top: 10,
            width: 60.0,
            height: 32,
        };
        let canvas = &mut crate::draw::base::tests::whole(&mut pixels, width);
        painter.focus_ring(canvas, 1.0, rect, 6.0, theme.raised);
        let at = |x: usize| pixels[26 * width + x];
        // Зазор в пиксель цветом поверхности, дальше кольцо `accent` шириной в два.
        assert_eq!(
            (at(19), at(18), at(17), at(16)),
            (theme.raised, theme.accent, theme.accent, 0)
        );
    }
}
