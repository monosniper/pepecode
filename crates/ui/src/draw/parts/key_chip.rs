//! Плашка сочетания вкладки "Клавиши".

use super::Painter;
use crate::draw::{FILL_HOVER, Face, Icon, Rect, Size, canvas::blend};

/// Плашка: подпись, вид, левый край и верх, поверхность под ней.
#[derive(Clone, Copy)]
pub struct KeyChip<'a> {
    pub label: &'a str,
    pub state: ChipState,
    pub at: (f32, i32),
    pub surface: u32,
    /// Под указателем плашка или её крестик.
    pub hovered: bool,
    /// Под указателем крестик.
    pub remove_hovered: bool,
    /// Плашку можно удалить: место под крестик есть всегда.
    pub removable: bool,
}

impl KeyChip<'_> {
    fn sign(&self, painter: &Painter) -> f32 {
        match self.state {
            ChipState::Conflicting => {
                painter.style.scale.icon(Size::S12) + painter.scaled(SIGN_GAP)
            }
            _ => 0.0,
        }
    }

    pub fn width(&self, painter: &Painter) -> f32 {
        let right = match self.removable && self.state != ChipState::Fixed {
            true => CROSS_GAP + CROSS + CROSS_PAD,
            false => PAD,
        };

        painter.scaled(PAD)
            + self.sign(painter)
            + painter.width(Face::Small, self.label)
            + painter.scaled(right)
    }

    /// Место крестика; у неудаляемой плашки его нет.
    pub fn remove_button(&self, painter: &Painter) -> Option<Rect> {
        let shown = self.removable && self.state != ChipState::Fixed;

        shown.then(|| Rect {
            left: self.at.0
                + painter.scaled(PAD)
                + self.sign(painter)
                + painter.width(Face::Small, self.label)
                + painter.scaled(CROSS_GAP),
            top: self.at.1,
            width: painter.scaled(CROSS),
            height: painter.style.scale.size(KEY_CHIP_HEIGHT),
        })
    }

    pub fn paint(&self, painter: &mut Painter) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let (left, top) = self.at;
        let rect = Rect {
            left,
            top,
            width: self.width(painter),
            height: scale.size(KEY_CHIP_HEIGHT),
        };
        let radius = painter.scaled(RADIUS);
        let hovered =
            self.hovered && !matches!(self.state, ChipState::Fixed | ChipState::Recording);
        if self.state == ChipState::Focus {
            painter.focus_ring(rect, radius, self.surface);
        }
        let edge = match self.state {
            ChipState::Recording => theme.accent,
            _ => theme.control,
        };
        let fill = match hovered {
            true => blend(self.surface, theme.text, FILL_HOVER),
            false => theme.background,
        };
        let place = (top, rect.height);
        painter.bordered_rect(
            (left, rect.right()),
            place,
            (radius, scale.ui.max(1.0)),
            (edge, fill),
        );
        let x = left + painter.scaled(PAD);
        if self.state == ChipState::Conflicting {
            painter.icon(
                Icon::Warning,
                Size::S12,
                (x, top, rect.height),
                theme.warning,
            );
        }
        let color = match self.state {
            ChipState::Normal | ChipState::Focus => theme.text,
            ChipState::Recording | ChipState::Conflicting => theme.dim,
            ChipState::Fixed => theme.disabled,
        };
        let at = (
            x + self.sign(painter),
            scale.centered(Face::Small, top, rect.height),
        );
        painter.write(Face::Small, self.label, at, color);
        if let Some(cross) = self
            .remove_button(painter)
            .filter(|_| hovered || self.state == ChipState::Focus)
        {
            let x = cross.left + (cross.width - scale.icon(Size::S12)) / 2.0;
            let color = if self.remove_hovered {
                theme.text
            } else {
                theme.dim
            };
            painter.icon(Icon::X, Size::S12, (x, top, rect.height), color);
        }
    }
}

/// Высота плашки, её поля и скругление при масштабе 1.
pub const KEY_CHIP_HEIGHT: f32 = 24.0;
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
