//! Полоса прокрутки: место, рисование и отметки у неё.

use pepe_ui::draw::{
    DrawList, Item, Scale, UiStyle,
    scrollbar::{CARET_MARK_INSET, MARK_REACH, MARK_THICK, PROBLEM_MARK},
};

/// Что отмечено у полосы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollbarMark {
    Caret,
    Problem { error: bool },
}

/// Левый край полосы в области шириной `width`.
pub fn left_edge(width: usize, scale: Scale) -> usize {
    pepe_ui::draw::scrollbar::bar_left(width, scale.ui)
}

/// Черта у левого края полосы и ползунок `thumb` (верх и длина) посередине неё в области `width`
/// на `height`; `alpha` - видимость от 0 до 255.
pub fn paint(
    out: &mut DrawList,
    style: &UiStyle,
    (width, height): (usize, usize),
    thumb: (f64, f64),
    alpha: u32,
) {
    let track = left_edge(width, style.scale);
    let (top, bottom) = (thumb.0 as usize, (thumb.0 + thumb.1) as usize);
    out.push(Item::FillAlpha {
        edges: (track, (track + style.scale.size(1.0)).min(width)),
        top: 0,
        height,
        color: style.theme.hair,
        alpha,
    });
    out.push(Item::Pill {
        edges: pepe_ui::draw::scrollbar::thumb_columns(width, style.scale.ui),
        top,
        height: bottom - top,
        color: style.theme.thumb,
        alpha,
    });
}

/// Отметка ряда `row` из `rows` у правого края области `width` на `height`.
pub fn mark(
    out: &mut DrawList,
    style: &UiStyle,
    (width, height): (usize, usize),
    row: (usize, usize),
    mark: ScrollbarMark,
) {
    let (theme, ui) = (&style.theme, style.scale.ui);
    let right = width as f32;
    let (edges, color) = match mark {
        ScrollbarMark::Caret => {
            let inset = CARET_MARK_INSET * ui;
            let track = left_edge(width, style.scale) as f32;

            ((track + inset, right - inset), theme.accent)
        }
        ScrollbarMark::Problem { error } => {
            let color = if error { theme.error } else { theme.warning };

            ((right - PROBLEM_MARK * ui, right), color)
        }
    };
    let top = pepe_ui::draw::scrollbar::mark_at(row, (height, style.line()), ui);
    out.fill(edges, top, style.scale.size(MARK_THICK), color);
}

/// Попадает ли точка `(x, y)` области `width` на `height` в отметку замечаний ряда `row` из
/// `rows`: отметка ловит указатель на полосу шире себя.
pub fn is_on_mark(
    style: &UiStyle,
    (width, height): (usize, usize),
    row: (usize, usize),
    (x, y): (f32, i32),
) -> bool {
    let ui = style.scale.ui;
    let top = pepe_ui::draw::scrollbar::mark_at(row, (height, style.line()), ui);
    let reach = style.scale.size(MARK_REACH) as i32;
    let thick = style.scale.size(MARK_THICK) as i32;

    x >= width as f32 - PROBLEM_MARK * ui
        && x < width as f32
        && (top - reach..top + thick + reach).contains(&y)
}
