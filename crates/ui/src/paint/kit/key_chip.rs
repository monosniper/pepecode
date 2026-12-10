//! Плашка сочетания вкладки "Клавиши" (`key_chip`): подпись сочетания в рамке поля, крестик
//! удаления справа (место под него у удаляемой плашки есть всегда - плашки не прыгают),
//! состояния: покой, под указателем, выбрана клавишами, запись, неизменяемая, перекрыта или
//! занята. Нажимаемая плашка сама оставляет себя и свой крестик в карте кадра.

use std::sync::Arc;

use super::{Canvas, Icon, Size, Target, Tip, blend, hits::Role};
use crate::paint::{FILL_HOVER, Face, Painter, Rect, size};

/// Высота плашки, её поля и скругление при масштабе 1.
pub(in crate::paint) const KEY_CHIP: f32 = 24.0;
const PAD: f32 = 8.0;
const RADIUS: f32 = 4.0;
/// Место крестика справа, промежуток до него и поле за ним.
const CROSS: f32 = 16.0;
const CROSS_GAP: f32 = 4.0;
const CROSS_PAD: f32 = 4.0;
/// Промежуток между значком предупреждения и подписью.
const SIGN_GAP: f32 = 4.0;

/// Вид плашки сочетания.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipLook {
    /// Покой: фон и рамка поля; под указателем - подложка наведения и крестик.
    Rest,
    /// Выбрана клавишами: кольцо фокуса и крестик.
    Focus,
    /// Идёт запись: рамка `accent`, подпись `dim`.
    Record,
    /// Неизменяемая: подпись `disabled`, не нажимается.
    Fixed,
    /// Перекрыта или занята: подпись `dim`, слева `warning`, подсказка с причиной.
    Warned,
}

/// Плашка для отрисовки: подпись, вид, левый край и верх, поверхность под ней, что она в
/// карте кадра (`None` - не нажимается), её крестик (`None` - плашку не удаляют) и подсказка
/// у перекрытой.
pub(in crate::paint) struct KeyChip<'a> {
    pub(crate) label: &'a str,
    pub(crate) look: ChipLook,
    pub(crate) at: (f32, i32),
    pub(crate) under: u32,
    pub(crate) target: Option<Target>,
    pub(crate) remove: Option<Target>,
    pub(crate) tip: Option<&'a str>,
}

impl Painter {
    /// Ширина плашки с подписью `label` вида `look`; `removable` - с местом под крестик.
    pub(in crate::paint) fn key_chip_width(
        &mut self,
        (label, look): (&str, ChipLook),
        removable: bool,
        scale: f32,
    ) -> f32 {
        let sign = match look {
            ChipLook::Warned => Size::S12.width(scale) + SIGN_GAP * scale,
            _ => 0.0,
        };
        let right = match removable && look != ChipLook::Fixed {
            true => (CROSS_GAP + CROSS + CROSS_PAD) * scale,
            false => PAD * scale,
        };

        PAD * scale + sign + self.measure(Face::Small, label, scale) + right
    }

    /// Рисует плашку `chip` и оставляет её в карте кадра; возвращает её ширину.
    pub(in crate::paint) fn key_chip(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        chip: KeyChip,
    ) -> f32 {
        let theme = self.theme;
        let look = chip.look;
        let removable = chip.remove.is_some();
        let width = self.key_chip_width((chip.label, look), removable, scale);
        let (left, top) = chip.at;
        let tall = size(KEY_CHIP, scale);
        let rect = Rect {
            left,
            top,
            width,
            height: tall,
        };
        let radius = RADIUS * scale;
        let hover = self.hover;
        let lit = [chip.target, chip.remove].contains(&Some(hover)) && hover != Target::Nothing;
        let lit = lit && !matches!(look, ChipLook::Fixed | ChipLook::Record);
        if look == ChipLook::Focus {
            self.focus_ring(canvas, scale, rect, radius, chip.under);
        }
        let edge = match look {
            ChipLook::Record => theme.accent,
            _ => theme.control,
        };
        let fill = match lit {
            true => blend(chip.under, theme.text, FILL_HOVER),
            false => theme.background,
        };
        let ring = scale.max(1.0);
        canvas.ringed(
            (left, left + width),
            (top, tall),
            (radius, ring),
            (edge, fill),
        );
        let target = chip
            .target
            .filter(|_| !matches!(look, ChipLook::Fixed | ChipLook::Record));
        match (target, chip.tip) {
            (Some(target), Some(tip)) => {
                let tip = Tip::Problem {
                    text: Arc::from(tip),
                    error: false,
                };
                self.hit_tip(canvas, rect, target, Role::Button, tip);
            }
            (Some(target), None) => self.hit(canvas, rect, target, Role::Button),
            (None, _) => {}
        }
        let mut x = left + PAD * scale;
        if look == ChipLook::Warned {
            let at = (x, Size::S12.top(top, tall, scale));
            self.icons
                .draw(canvas, scale, Icon::Warning, Size::S12, at, theme.warning);
            x += Size::S12.width(scale) + SIGN_GAP * scale;
        }
        let color = match look {
            ChipLook::Rest | ChipLook::Focus => theme.text,
            ChipLook::Record | ChipLook::Warned => theme.dim,
            ChipLook::Fixed => theme.disabled,
        };
        let at = (x, Face::Small.centered(top, tall, scale));
        let wide = self.write(canvas, scale, Face::Small, chip.label, at, color);
        if let Some(cross) = chip.remove.filter(|_| look != ChipLook::Fixed) {
            let from = x + wide + CROSS_GAP * scale;
            let place = Rect {
                left: from,
                top,
                width: CROSS * scale,
                height: tall,
            };
            self.hit(canvas, place, cross, Role::Button);
            if lit || look == ChipLook::Focus {
                let sign = Size::S12.width(scale);
                let at = (
                    from + (CROSS * scale - sign) / 2.0,
                    Size::S12.top(top, tall, scale),
                );
                let color = if self.hover == cross {
                    theme.text
                } else {
                    theme.dim
                };
                self.icons
                    .draw(canvas, scale, Icon::X, Size::S12, at, color);
            }
        }

        width
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::kit::Zone;

    fn chip(look: ChipLook) -> KeyChip<'static> {
        KeyChip {
            label: "Ctrl+D",
            look,
            at: (10.0, 10),
            under: 0,
            target: Some(Target::Zone(Zone::Pane)),
            remove: Some(Target::Footer),
            tip: None,
        }
    }

    #[test]
    fn chip_keeps_the_place_of_its_cross_and_leaves_itself_in_the_map() {
        let mut painter = Painter::new();
        let label = "Ctrl+D";
        let mut width = |look| painter.key_chip_width((label, look), true, 1.0);
        // Крестик виден не всегда, а место под него - всегда: плашка не прыгает.
        let rest = width(ChipLook::Rest);
        assert_eq!(width(ChipLook::Focus), rest);
        assert!(width(ChipLook::Fixed) < rest);
        assert!(width(ChipLook::Warned) > rest);
        let mut pixels = vec![0; 200 * 50];
        let canvas = &mut crate::paint::tests::whole(&mut pixels, 200);
        assert_eq!(painter.key_chip(canvas, 1.0, chip(ChipLook::Rest)), rest);
        let hits = painter.hits();
        let at = |x: f64| hits.at((x, 20.0)).map(|hit| hit.target);
        assert_eq!(at(12.0), Some(Target::Zone(Zone::Pane)));
        assert_eq!(at(10.0 + f64::from(rest) - 8.0), Some(Target::Footer));
        // Плашка записи не нажимается.
        let mut painter = Painter::new();
        painter.key_chip(canvas, 1.0, chip(ChipLook::Record));
        assert!(painter.hits().at((12.0, 20.0)).is_none());
    }
}
