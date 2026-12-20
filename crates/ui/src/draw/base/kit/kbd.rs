//! Клавиша-подсказка (`Kbd`): на поднятой поверхности и на основной кнопке.

use super::{Canvas, blend};
use crate::draw::base::{Face, Painter, size};
use crate::keys::Act;

/// Высота клавиши-подсказки, её поля и скругление (`Kbd`).
pub(crate) const KBD: f32 = 18.0;
pub(crate) const KBD_PAD: f32 = 4.0;
/// Доля цвета надписи в клавише на основной кнопке (`opacity: .7`).
pub(crate) const KBD_ON: u32 = 0xb3;

impl Painter {
    /// Рисует клавишу-подсказку - сочетание действия `act` из раскладки - с левым краем `x`,
    /// посередине полосы с верхом `top` и высотой `height`; возвращает её ширину, у действия
    /// без сочетания - 0. На основной кнопке с заливкой `on` клавиша - обводка и надпись цветом
    /// надписи кнопки, приглушённо.
    pub(crate) fn kbd(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        act: Act,
        (x, top, height): (f32, i32, usize),
        on: Option<u32>,
    ) -> f32 {
        let key = self.keys.get(act).to_owned();
        if key.is_empty() {
            return 0.0;
        }
        let key = key.as_str();
        let pad = KBD_PAD * scale;
        let width = self.measure(Face::Small, key, scale) + 2.0 * pad;
        let tall = size(KBD, scale);
        let y = top + (height as i32 - tall as i32) / 2;
        let ring = size(1.0, scale);
        let color = match on {
            Some(fill) => {
                let edge = blend(fill, self.theme.on_primary, KBD_ON);
                canvas.ringed((x, x + width), (y, tall), (pad, ring as f32), (edge, fill));
                edge
            }
            None => {
                canvas.round((x, x + width), y, tall, pad, self.raised_hover());
                let bottom = y + (tall - ring) as i32;
                canvas.fill(x + pad, x + width - pad, bottom, ring, self.raised_hair());
                self.theme.dim
            }
        };
        let at = (x + pad, Face::Small.centered(y, tall, scale));
        self.write(canvas, scale, Face::Small, key, at, color);

        width
    }

    /// Ширина клавиши-подсказки действия `act`; без сочетания - 0.
    pub(crate) fn kbd_width(&mut self, act: Act, scale: f32) -> f32 {
        let key = self.keys.get(act).to_owned();
        match key.is_empty() {
            true => 0.0,
            false => self.measure(Face::Small, &key, scale) + 2.0 * KBD_PAD * scale,
        }
    }

    /// Подпись сочетания действия `act` из раскладки; пустая - сочетания нет.
    pub fn key(&self, act: Act) -> &str {
        self.keys.get(act)
    }
}
