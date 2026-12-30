//! Полоса прокрутки: где она стоит, как рисуется и какие отметки у неё есть.

use pepe_ui::draw::{
    DrawList, Item, Scale, UiStyle,
    scrollbar::{CARET_MARK_INSET, MARK_REACH, MARK_THICK, PROBLEM_MARK},
};

/// Какой прокруткой управляет полоса: вниз - она у правого края области, вбок - у нижнего.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollbarAxis {
    Vertical,
    Horizontal,
}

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

/// Рисует черту между полосой и содержимым и ползунок `thumb` (начало и длина) посередине полосы.
/// Размер области - `width` на `height`, `alpha` - видимость от 0 до 255.
pub fn paint(
    out: &mut DrawList,
    style: &UiStyle,
    axis: ScrollbarAxis,
    (width, height): (usize, usize),
    thumb: (f64, f64),
    alpha: u32,
) {
    let (length, thickness) = match axis {
        ScrollbarAxis::Vertical => (height, width),
        ScrollbarAxis::Horizontal => (width, height),
    };
    let bar_start = left_edge(thickness, style.scale);
    let rule = (
        bar_start,
        (bar_start + style.scale.size(1.0)).min(thickness),
    );
    // Отрезки вдоль полосы и поперёк неё - в края и строки примитива.
    let window_edges = |along_axis: (usize, usize), across_axis: (usize, usize)| match axis {
        ScrollbarAxis::Vertical => (across_axis, along_axis),
        ScrollbarAxis::Horizontal => (along_axis, across_axis),
    };
    let (edges, (top, bottom)) = window_edges((0, length), rule);
    out.push(Item::FillAlpha {
        edges,
        top,
        height: bottom - top,
        color: style.theme.hair,
        alpha,
    });
    let (edges, (top, bottom)) = window_edges(
        (thumb.0 as usize, (thumb.0 + thumb.1) as usize),
        pepe_ui::draw::scrollbar::thumb_columns(thickness, style.scale.ui),
    );
    out.push(Item::Pill {
        edges,
        top,
        height: bottom - top,
        color: style.theme.thumb,
        alpha,
    });
}

/// Рисует отметку у правого края области `width` на `height`; `row` - ряд и
/// сколько рядов бывает вверху.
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
            let bar_left = left_edge(width, style.scale) as f32;

            ((bar_left + inset, right - inset), theme.accent)
        }
        ScrollbarMark::Problem { error } => {
            let color = if error { theme.error } else { theme.warning };

            ((right - PROBLEM_MARK * ui, right), color)
        }
    };
    let top = pepe_ui::draw::scrollbar::mark_at(row, (height, style.line()), ui);
    out.fill(edges, top, style.scale.size(MARK_THICK), color);
}

/// Попадает ли точка `(x, y)` области `width` на `height` в отметку замечаний; `row` - ряд и
/// сколько рядов бывает вверху. Указатель попадает и чуть выше и ниже самой отметки.
pub fn is_on_mark(
    style: &UiStyle,
    (width, height): (usize, usize),
    row: (usize, usize),
    (x, y): (f32, i32),
) -> bool {
    let ui = style.scale.ui;
    let top = pepe_ui::draw::scrollbar::mark_at(row, (height, style.line()), ui);
    let hit_distance = style.scale.size(MARK_REACH) as i32;
    let thickness = style.scale.size(MARK_THICK) as i32;

    x >= width as f32 - PROBLEM_MARK * ui
        && x < width as f32
        && (top - hit_distance..top + thickness + hit_distance).contains(&y)
}
