//! Плашка с сочетанием клавиш на вкладке "Клавиши".

use super::Painter;
use crate::draw::{FILL_HOVER, Face, Fit, Icon, Rect, Size, canvas::blend};

/// Плашка сочетания: `at` - левый край и верх, `surface` - цвет поверхности под ней.
#[derive(Clone, Copy)]
pub struct KeyChip<'a> {
    pub label: &'a str,
    pub state: ChipState,
    pub at: (f32, i32),
    pub surface: u32,
    /// Указатель над плашкой или её крестиком.
    pub hovered: bool,
    /// Указатель над крестиком.
    pub remove_hovered: bool,
    /// Плашку можно удалить: место под крестик оставлено всегда, даже когда его не видно.
    pub removable: bool,
    /// Плашке, которой мало этой ширины, укорачивают подпись.
    pub max_width: f32,
}

impl KeyChip<'_> {
    fn warning_width(&self, painter: &Painter) -> f32 {
        match self.state {
            ChipState::Conflicting => {
                painter.style.scale.icon(Size::S12) + painter.scaled(SIGN_GAP)
            }
            _ => 0.0,
        }
    }

    fn has_remove_button(&self) -> bool {
        self.removable && self.state != ChipState::Recording
    }

    pub fn width(&self, painter: &Painter) -> f32 {
        let content = self.room_around(painter) + painter.width(Face::Small, self.label);

        content.min(self.max_width)
    }

    /// Ширина плашки без подписи.
    fn room_around(&self, painter: &Painter) -> f32 {
        let right_padding = match self.has_remove_button() {
            true => CROSS_GAP + CROSS + CROSS_PAD,
            false => PAD,
        };

        painter.scaled(PAD) + self.warning_width(painter) + painter.scaled(right_padding)
    }

    /// Ширина места подписи.
    fn label_room(&self, painter: &Painter) -> f32 {
        (self.width(painter) - self.room_around(painter)).max(0.0)
    }

    /// Место крестика; `None`, если плашку удалить нельзя.
    pub fn remove_button(&self, painter: &Painter) -> Option<Rect> {
        self.has_remove_button().then(|| Rect {
            left: self.at.0
                + painter.scaled(PAD)
                + self.warning_width(painter)
                + self.label_room(painter)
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
        let is_hovered = self.hovered && self.state != ChipState::Recording;
        if self.state == ChipState::Focus {
            painter.focus_ring(rect, radius, self.surface);
        }
        let border_color = match self.state {
            ChipState::Recording => theme.accent,
            _ => theme.control,
        };
        let fill = match is_hovered {
            true => blend(self.surface, theme.text, FILL_HOVER),
            false => theme.background,
        };
        let rows = (top, rect.height);
        painter.bordered_rect(
            (left, rect.right()),
            rows,
            (radius, scale.ui.max(1.0)),
            (border_color, fill),
        );
        let icon_left = left + painter.scaled(PAD);
        if self.state == ChipState::Conflicting {
            painter.icon(
                Icon::Warning,
                Size::S12,
                (icon_left, top, rect.height),
                theme.warning,
            );
        }
        let color = match self.state {
            ChipState::Normal | ChipState::Focus => theme.text,
            ChipState::Recording | ChipState::Conflicting => theme.dim,
        };
        let text_left = icon_left + self.warning_width(painter);
        let text_right = text_left + self.label_room(painter);
        let row = ((text_left, text_right), top, rect.height);
        painter.write_row((Face::Small, self.label), row, Fit::CutEnd, color);
        if let Some(remove_button) = self
            .remove_button(painter)
            .filter(|_| is_hovered || self.state == ChipState::Focus)
        {
            let icon_left =
                remove_button.left + (remove_button.width - scale.icon(Size::S12)) / 2.0;
            let color = if self.remove_hovered {
                theme.text
            } else {
                theme.dim
            };
            painter.icon(Icon::X, Size::S12, (icon_left, top, rect.height), color);
        }
    }
}

/// Высота плашки, её поля и скругление при масштабе 1.
pub const KEY_CHIP_HEIGHT: f32 = 24.0;
pub(crate) const PAD: f32 = 8.0;
pub(crate) const RADIUS: f32 = 4.0;
/// Ширина крестика справа, промежуток до него и поле за ним.
pub(crate) const CROSS: f32 = 16.0;
pub(crate) const CROSS_GAP: f32 = 4.0;
pub(crate) const CROSS_PAD: f32 = 4.0;
/// Промежуток между значком предупреждения и подписью.
pub(crate) const SIGN_GAP: f32 = 4.0;

/// Состояние плашки сочетания.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipState {
    /// Покой: фон и рамка поля. Под указателем появляются подложка наведения и крестик.
    Normal,
    /// Выбрана клавишами: рисуются кольцо фокуса и крестик.
    Focus,
    /// Идёт запись: рамка `accent`, подпись `dim`.
    Recording,
    /// Перекрыта или занята: подпись `dim`, слева значок `warning`, причина - в подсказке.
    Conflicting,
}
