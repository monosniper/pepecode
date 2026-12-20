//! Плашка-подсказка (`Elevation::Chip`) и подсказка кнопки под указателем из карты кадра.

use std::{ops::Range, time::Instant};

use super::{
    Canvas, Layer, Role,
    float::{Elevation, anchor},
    hits::Tip,
};
use crate::draw::base::{Face, Painter, Rect, Target, size};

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

    /// Подсказка параметров у курсора поверх всего: над строкой, низ которой - точка `at`,
    /// а не влезает - под ней (строку набора не закрывает). Подпись `label` кодом: текущий
    /// параметр (`active`, символы подписи) - цветом текста, остальное приглушённо; справа -
    /// приглушённая подпись `hint` (номер перегрузки). Закрывает свою площадь в карте кадра.
    pub fn signature_tip(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        at: (f64, f64),
        (label, active): (&str, Option<Range<usize>>),
        hint: &str,
    ) {
        let (pad, gap) = (CHIP_PAD * scale, CHIP_GAP * scale);
        let space = if hint.is_empty() { 0.0 } else { gap };
        let wide = self.measure(Face::Mono, label, scale)
            + space
            + self.measure(Face::Caption, hint, scale);
        let (width, height) = ((wide + 2.0 * pad).round(), size(CHIP, scale));
        let line = crate::draw::base::line_height(scale) as i32;
        let above = at.1 as i32 - line - gap as i32 - height as i32;
        let top = match above >= 0 {
            true => above,
            false => at.1 as i32 + gap as i32,
        };
        let room = canvas.area.width as f32 - width;
        let rect = Rect {
            left: (at.0 as f32)
                .min(room - pad)
                .max(pad.min(room).max(0.0))
                .round(),
            top,
            width,
            height,
        };
        let canvas = &mut canvas.above(Layer::Over);
        self.float(canvas, scale, rect, Elevation::Chip);
        let byte = |at: usize| {
            label
                .char_indices()
                .nth(at)
                .map_or(label.len(), |(at, _)| at)
        };
        let (start, end) = active.map_or((0, 0), |range| (byte(range.start), byte(range.end)));
        let parts = [
            (&label[..start], self.theme.dim),
            (&label[start..end], self.theme.text),
            (&label[end..], self.theme.dim),
        ];
        let mut x = rect.left + pad;
        let y = Face::Mono.centered(rect.top, height, scale);
        for (part, color) in parts.into_iter().filter(|(part, _)| !part.is_empty()) {
            x += self.write(canvas, scale, Face::Mono, part, (x, y), color);
        }
        let y = Face::Caption.centered(rect.top, height, scale);
        self.write(
            canvas,
            scale,
            Face::Caption,
            hint,
            (x + space, y),
            self.theme.dim,
        );
        self.hit(canvas, rect, Target::Signature, Role::Area);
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
            Tip::Button { name, act } => {
                let key = act.map_or("", |act| self.keys.get(act));
                let key = match key.is_empty() {
                    true => String::new(),
                    false => format!("· {key}"),
                };
                let tall = size(CHIP, scale) as i32;
                let at = (
                    rect.right() + CHIP_GAP * scale,
                    rect.top + (rect.height as i32 - tall) / 2,
                );
                let canvas = &mut canvas.above(Layer::Over);
                self.chip(canvas, scale, at, (Face::Caption, name), &key);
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
    use crate::draw::base::Target;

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
            let canvas = &mut crate::draw::base::tests::whole(pixels, width);
            painter.hit(
                canvas,
                rect,
                Target::Rail,
                crate::draw::base::kit::Role::Button,
            );
            let tip = Tip::Button {
                name: "Файлы",
                act: Some(crate::keys::Act::PanelFiles),
            };
            painter.tip(Target::Rail, tip.clone());
            painter.button_tip(canvas, 1.0, Instant::now());
            assert_eq!(painter.hits().pointer_hit((20.0, 30.0)).tip, Some(tip));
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
