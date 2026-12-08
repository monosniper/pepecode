//! Плашка-подсказка (`Lift::Chip`) и подсказка кнопки под указателем из карты кадра.

use std::time::Instant;

use super::{
    Canvas, Layer,
    float::{Lift, anchor},
    hits::Tip,
};
use crate::paint::{Face, Painter, Rect, size};

/// Плашка-подсказка: высота, поля, промежуток между текстом и подписью.
pub(crate) const CHIP: f32 = 24.0;
const CHIP_PAD: f32 = 8.0;
const CHIP_GAP: f32 = 6.0;

impl Painter {
    /// Плашка-подсказка (`Lift::Chip`) с левым верхним углом `at`: текст `text` начертанием
    /// `face` и приглушённая подпись `hint` через промежуток (пустая не рисуется).
    pub(in crate::paint) fn chip(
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
        self.float(canvas, scale, rect, Lift::Chip);
        let x = rect.left + pad;
        let at = (x, face.centered(rect.top, tall, scale));
        let wrote = self.write(canvas, scale, face, text, at, self.theme.text);
        let at = (
            x + wrote + space,
            Face::Caption.centered(rect.top, tall, scale),
        );
        self.write(canvas, scale, Face::Caption, hint, at, self.theme.dim);
    }

    /// Короткая подсказка `text` у точки `at` холста `canvas` (под строкой с ней, у края - над
    /// ней) поверх всего; в карту кадра не встаёт: гаснет от движения указателя.
    pub fn point_tip(&mut self, canvas: &mut Canvas, scale: f32, at: (f64, f64), text: &str) {
        let wide = (self.measure(Face::Caption, text, scale) + 2.0 * CHIP_PAD * scale).round();
        let place = (wide, size(CHIP, scale));
        let rect = anchor(
            scale,
            at,
            place,
            canvas.area,
            (CHIP_GAP as i32, CHIP_PAD * scale),
        );
        let canvas = &mut canvas.above(Layer::Over);
        self.chip(
            canvas,
            scale,
            (rect.left, rect.top),
            (Face::Caption, text),
            "",
        );
    }

    /// Подсказка элемента под указателем из карты кадра поверх всего на холсте окна `canvas`:
    /// у кнопки (`Tip::Button`) - плашка справа от неё, строка (`Tip::Text`) - под элементом,
    /// когда выйдет задержка вида подсказки от наведения. Пока она не вышла, возвращает, когда
    /// нужен кадр с подсказкой; `now` - время кадра.
    pub fn button_tip(&mut self, canvas: &mut Canvas, scale: f32, now: Instant) -> Option<Instant> {
        let hit = (self.hits().find(self.hover)).and_then(|hit| Some((hit.rect, hit.tip.clone()?)));
        let under = hit.as_ref().map(|(_, tip)| (self.hover, tip));
        let at = self.tip_wait.due(under, now)?;
        if at > now {
            return Some(at);
        }
        let (rect, tip) = hit?;
        match tip {
            Tip::Button { name, key } => {
                let tall = size(CHIP, scale) as i32;
                let at = (
                    rect.right() + CHIP_GAP * scale,
                    rect.top + (rect.height as i32 - tall) / 2,
                );
                let canvas = &mut canvas.above(Layer::Over);
                self.chip(canvas, scale, at, (Face::Caption, name), key);
            }
            Tip::Text(text) => {
                let at = (
                    f64::from(rect.left),
                    f64::from(rect.top + rect.height as i32),
                );
                self.point_tip(canvas, scale, at, &text);
            }
            Tip::Problem { .. } => {}
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::Target;

    #[test]
    fn chip_without_hint_is_as_wide_as_its_text() {
        let mut painter = Painter::new();
        let theme = painter.theme;
        let width = 300;
        let mut pixels = vec![theme.chrome; width * 40];
        let canvas = &mut crate::paint::tests::whole(&mut pixels, width);
        painter.chip(canvas, 1.0, (10.0, 8), (Face::Small, "1920 × 1080"), "");
        let text = painter.measure(Face::Small, "1920 × 1080", 1.0);
        let right = (10.0 + text + 2.0 * CHIP_PAD).round() as usize;
        let row = 20 * width;
        assert_eq!(pixels[row + right - 2], theme.raised);
        assert_ne!(pixels[row + right + 4], theme.raised);
    }

    #[test]
    fn button_tip_comes_from_the_map_right_of_the_lit_button() {
        let mut painter = Painter::new();
        let theme = painter.theme;
        let width = 300;
        let mut pixels = vec![theme.chrome; width * 60];
        let rect = Rect {
            left: 10.0,
            top: 20,
            width: 24.0,
            height: 24,
        };
        let frame = |painter: &mut Painter, pixels: &mut [u32], lit: bool| {
            painter.hover(if lit { Target::Rail } else { Target::Nothing });
            painter.begin();
            let canvas = &mut crate::paint::tests::whole(pixels, width);
            painter.hit(canvas, rect, Target::Rail, crate::paint::kit::Role::Button);
            let tip = Tip::Button {
                name: "Файлы",
                key: "· Alt+1",
            };
            painter.tip(Target::Rail, tip.clone());
            painter.button_tip(canvas, 1.0, Instant::now());
            assert_eq!(painter.hits().aim((20.0, 30.0)).tip, Some(tip));
        };
        frame(&mut painter, &mut pixels, false);
        assert!(pixels.iter().all(|&pixel| pixel == theme.chrome));
        frame(&mut painter, &mut pixels, true);
        // Плашка - справа от кнопки на её высоте, кнопку не закрывает.
        let x = (rect.right() + CHIP_GAP + 4.0) as usize;
        assert_eq!(pixels[32 * width + x], theme.raised);
        assert_eq!(pixels[32 * width + 20], theme.chrome);
    }
}
