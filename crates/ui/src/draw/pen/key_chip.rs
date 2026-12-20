//! Плашка сочетания вкладки "Клавиши".

use super::Pen;
use crate::draw::{FILL_HOVER, Face, Icon, Rect, Size, canvas::blend};

/// Плашка: подпись, вид, левый край и верх, поверхность под ней.
#[derive(Clone, Copy)]
pub struct KeyChip<'a> {
    pub label: &'a str,
    pub look: ChipLook,
    pub at: (f32, i32),
    pub under: u32,
    /// Под указателем плашка или её крестик.
    pub lit: bool,
    /// Под указателем крестик.
    pub cross: bool,
    /// Плашку можно удалить: место под крестик есть всегда.
    pub removable: bool,
}

impl KeyChip<'_> {
    fn sign(&self, pen: &Pen) -> f32 {
        match self.look {
            ChipLook::Warned => pen.look.scale.icon(Size::S12) + pen.ui(SIGN_GAP),
            _ => 0.0,
        }
    }

    pub fn width(&self, pen: &Pen) -> f32 {
        let right = match self.removable && self.look != ChipLook::Fixed {
            true => CROSS_GAP + CROSS + CROSS_PAD,
            false => PAD,
        };

        pen.ui(PAD) + self.sign(pen) + pen.width(Face::Small, self.label) + pen.ui(right)
    }

    /// Место крестика; у неудаляемой плашки его нет.
    pub fn cross(&self, pen: &Pen) -> Option<Rect> {
        let shown = self.removable && self.look != ChipLook::Fixed;

        shown.then(|| Rect {
            left: self.at.0
                + pen.ui(PAD)
                + self.sign(pen)
                + pen.width(Face::Small, self.label)
                + pen.ui(CROSS_GAP),
            top: self.at.1,
            width: pen.ui(CROSS),
            height: pen.look.scale.size(KEY_CHIP),
        })
    }

    pub fn paint(&self, pen: &mut Pen) {
        let (theme, scale) = (&pen.look.theme, pen.look.scale);
        let (left, top) = self.at;
        let rect = Rect {
            left,
            top,
            width: self.width(pen),
            height: scale.size(KEY_CHIP),
        };
        let radius = pen.ui(RADIUS);
        let lit = self.lit && !matches!(self.look, ChipLook::Fixed | ChipLook::Record);
        if self.look == ChipLook::Focus {
            pen.focus_ring(rect, radius, self.under);
        }
        let edge = match self.look {
            ChipLook::Record => theme.accent,
            _ => theme.control,
        };
        let fill = match lit {
            true => blend(self.under, theme.text, FILL_HOVER),
            false => theme.background,
        };
        let place = (top, rect.height);
        pen.ringed(
            (left, rect.right()),
            place,
            (radius, scale.ui.max(1.0)),
            (edge, fill),
        );
        let x = left + pen.ui(PAD);
        if self.look == ChipLook::Warned {
            pen.icon(
                Icon::Warning,
                Size::S12,
                (x, top, rect.height),
                theme.warning,
            );
        }
        let color = match self.look {
            ChipLook::Rest | ChipLook::Focus => theme.text,
            ChipLook::Record | ChipLook::Warned => theme.dim,
            ChipLook::Fixed => theme.disabled,
        };
        let at = (
            x + self.sign(pen),
            scale.centered(Face::Small, top, rect.height),
        );
        pen.write(Face::Small, self.label, at, color);
        if let Some(cross) = self
            .cross(pen)
            .filter(|_| lit || self.look == ChipLook::Focus)
        {
            let x = cross.left + (cross.width - scale.icon(Size::S12)) / 2.0;
            let color = if self.cross { theme.text } else { theme.dim };
            pen.icon(Icon::X, Size::S12, (x, top, rect.height), color);
        }
    }
}

/// Высота плашки, её поля и скругление при масштабе 1.
pub const KEY_CHIP: f32 = 24.0;
pub(crate) const PAD: f32 = 8.0;
pub(crate) const RADIUS: f32 = 4.0;
/// Место крестика справа, промежуток до него и поле за ним.
pub(crate) const CROSS: f32 = 16.0;
pub(crate) const CROSS_GAP: f32 = 4.0;
pub(crate) const CROSS_PAD: f32 = 4.0;
/// Промежуток между значком предупреждения и подписью.
pub(crate) const SIGN_GAP: f32 = 4.0;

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
