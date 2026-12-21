//! Плашка сочетания вкладки "Клавиши".

use super::Pen;
use crate::draw::{FILL_HOVER, Face, Icon, Rect, Size, canvas::blend};

/// Плашка: подпись, вид, левый край и верх, поверхность под ней.
#[derive(Clone, Copy)]
pub struct KeyChip<'a> {
    pub label: &'a str,
    pub look: ChipState,
    pub at: (f32, i32),
    pub under: u32,
    /// Под указателем плашка или её крестик.
    pub lit: bool,
    /// Под указателем крестик.
    pub remove_hovered: bool,
    /// Плашку можно удалить: место под крестик есть всегда.
    pub removable: bool,
}

impl KeyChip<'_> {
    fn sign(&self, pen: &Pen) -> f32 {
        match self.look {
            ChipState::Conflicting => pen.look.scale.icon(Size::S12) + pen.scaled(SIGN_GAP),
            _ => 0.0,
        }
    }

    pub fn width(&self, pen: &Pen) -> f32 {
        let right = match self.removable && self.look != ChipState::Fixed {
            true => CROSS_GAP + CROSS + CROSS_PAD,
            false => PAD,
        };

        pen.scaled(PAD) + self.sign(pen) + pen.width(Face::Small, self.label) + pen.scaled(right)
    }

    /// Место крестика; у неудаляемой плашки его нет.
    pub fn remove_button(&self, pen: &Pen) -> Option<Rect> {
        let shown = self.removable && self.look != ChipState::Fixed;

        shown.then(|| Rect {
            left: self.at.0
                + pen.scaled(PAD)
                + self.sign(pen)
                + pen.width(Face::Small, self.label)
                + pen.scaled(CROSS_GAP),
            top: self.at.1,
            width: pen.scaled(CROSS),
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
        let radius = pen.scaled(RADIUS);
        let lit = self.lit && !matches!(self.look, ChipState::Fixed | ChipState::Recording);
        if self.look == ChipState::Focus {
            pen.focus_ring(rect, radius, self.under);
        }
        let edge = match self.look {
            ChipState::Recording => theme.accent,
            _ => theme.control,
        };
        let fill = match lit {
            true => blend(self.under, theme.text, FILL_HOVER),
            false => theme.background,
        };
        let place = (top, rect.height);
        pen.bordered_rect(
            (left, rect.right()),
            place,
            (radius, scale.ui.max(1.0)),
            (edge, fill),
        );
        let x = left + pen.scaled(PAD);
        if self.look == ChipState::Conflicting {
            pen.icon(
                Icon::Warning,
                Size::S12,
                (x, top, rect.height),
                theme.warning,
            );
        }
        let color = match self.look {
            ChipState::Normal | ChipState::Focus => theme.text,
            ChipState::Recording | ChipState::Conflicting => theme.dim,
            ChipState::Fixed => theme.disabled,
        };
        let at = (
            x + self.sign(pen),
            scale.centered(Face::Small, top, rect.height),
        );
        pen.write(Face::Small, self.label, at, color);
        if let Some(cross) = self
            .remove_button(pen)
            .filter(|_| lit || self.look == ChipState::Focus)
        {
            let x = cross.left + (cross.width - scale.icon(Size::S12)) / 2.0;
            let color = if self.remove_hovered {
                theme.text
            } else {
                theme.dim
            };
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
pub enum ChipState {
    /// Покой: фон и рамка поля; под указателем - подложка наведения и крестик.
    Normal,
    /// Выбрана клавишами: кольцо фокуса и крестик.
    Focus,
    /// Идёт запись: рамка `accent`, подпись `dim`.
    Recording,
    /// Неизменяемая: подпись `disabled`, не нажимается.
    Fixed,
    /// Перекрыта или занята: подпись `dim`, слева `warning`, подсказка с причиной.
    Conflicting,
}
