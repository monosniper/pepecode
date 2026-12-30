//! Переключатель из сегментов (`pc-seg`): вдавленная рамка и кнопки в ней, выбранная приподнята.

use super::Painter;
use crate::draw::{FILL_HOVER, Face, Fit, HAIRLINE_ALPHA, Rect, canvas::blend};

/// Состояние сегмента.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SegmentState {
    Plain,
    Chosen,
    Hovered,
    Disabled,
}

impl Painter<'_> {
    /// Рисует рамку `rect` переключателя, который стоит на поверхности цвета `surface`.
    pub(super) fn segments_frame(&mut self, rect: Rect, surface: u32) {
        let theme = &self.style.theme;
        let hair = blend(surface, theme.text, HAIRLINE_ALPHA);
        self.bordered_rect(
            (rect.left, rect.right()),
            (rect.top, rect.height),
            (self.scaled(6.0), self.style.scale.size(1.0) as f32),
            (hair, theme.inset),
        );
    }

    /// Рисует сегмент `rect` с надписью `label`.
    pub(super) fn segment(&mut self, rect: Rect, label: &str, state: SegmentState) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let (columns, rows) = ((rect.left, rect.right()), (rect.top, rect.height));
        let color = match state {
            SegmentState::Chosen => {
                let border_color = blend(theme.raised, theme.text, CHOSEN_BORDER_ALPHA);
                let shape = (self.scaled(4.0), scale.size(1.0) as f32);
                self.bordered_rect(columns, rows, shape, (border_color, theme.raised));
                theme.text
            }
            SegmentState::Disabled => theme.disabled,
            SegmentState::Hovered => {
                let fill = blend(theme.inset, theme.text, FILL_HOVER);
                self.out.round(columns, rows, self.scaled(4.0), fill);
                theme.text
            }
            SegmentState::Plain => theme.muted,
        };
        let padding = self.scaled(SEGMENT_PAD);
        let edges = (rect.left + padding, rect.right() - padding);
        let row = (edges, rect.top, rect.height);
        self.write_row((Face::Label, label), row, Fit::CutEnd, color);
    }

    /// Ширина сегмента с надписью `label`.
    pub(super) fn segment_width(&self, label: &str) -> f32 {
        self.width(Face::Label, label) + 2.0 * self.scaled(SEGMENT_PAD)
    }
}

/// Отступ сегмента от рамки и надписи от краёв сегмента при масштабе 1.
pub(crate) const SEGMENT_INSET: f32 = 2.0;
pub(crate) const SEGMENT_PAD: f32 = 12.0;
/// Непрозрачность рамки выбранного сегмента.
const CHOSEN_BORDER_ALPHA: u32 = 0x26;
