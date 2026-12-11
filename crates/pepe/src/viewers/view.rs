//! Чтение просмотрщиков для кадра: рамка PDF в области вкладки.

use crate::{
    paint::{self, Area},
    viewers::pdf_viewer::{Frame, PAGE_GAP, STRIP, THUMB, THUMB_GAP, WIDEST},
};

/// Рамка PDF в области вкладки `area` при масштабе `scale` и ширине знака кода `cell`.
pub(crate) fn pdf_frame(area: Area, scale: f32, cell: f32) -> Frame {
    let line = paint::line_height(scale);
    let (thumb, column) = ((THUMB * scale) as usize, (STRIP * scale) as usize);
    let pad = column.saturating_sub(thumb) / 2;
    let strip = area.width.saturating_sub(column);
    let width = (strip as f32 - 4.0 * cell).clamp(100.0, WIDEST) as usize;

    Frame {
        left: strip.saturating_sub(width) / 2,
        width,
        gap: (PAGE_GAP * scale) as usize,
        thumb_gap: (THUMB_GAP * scale) as usize,
        view: area.height,
        line,
        strip,
        thumb,
        pad,
    }
}
