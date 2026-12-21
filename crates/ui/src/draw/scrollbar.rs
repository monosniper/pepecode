//! Полоса прокрутки редактора: черта, ползунок, отметки строки курсора и замечаний.

use crate::draw::geom::scaled;

/// Ширина полосы прокрутки у правого края кадра и ширина ползунка посередине неё.
const BAR_WIDTH: f32 = 14.0;
const THUMB_WIDTH: f32 = 6.0;
/// Отметки у правого края: толщина, длина отметки замечания, отступ отметки строки курсора
/// от краёв полосы.
pub const MARK_THICK: f32 = 2.0;
pub const PROBLEM_MARK: f32 = 4.0;
/// Сколько пикселей над и под отметкой замечания ещё ловят указатель, при масштабе 1.
pub const MARK_REACH: f32 = 2.0;
pub const CARET_MARK_INSET: f32 = 2.0;
/// Наименьшая длина ползунка.
const THUMB_MIN: f32 = 24.0;

/// Левый край полосы прокрутки в редакторе шириной `width`.
pub fn bar_left(width: usize, scale: f32) -> usize {
    width.saturating_sub((BAR_WIDTH * scale) as usize)
}

/// Левый и правый край ползунка в редакторе шириной `width`.
pub fn thumb_columns(width: usize, scale: f32) -> (usize, usize) {
    let left = bar_left(width, scale) + ((BAR_WIDTH - THUMB_WIDTH) * scale / 2.0) as usize;

    (
        left.min(width),
        (left + scaled(THUMB_WIDTH, scale)).min(width),
    )
}

/// Верх отметки ряда `row` из `rows` в области высотой `height` с рядами высотой `line`.
pub fn mark_at((row, rows): (usize, usize), (height, line): (usize, usize), scale: f32) -> i32 {
    let text = height as f64;
    let visible = text / line as f64;
    let rows = rows.saturating_sub(1) as f64 + visible;
    let y = row as f64 / rows.max(1.0) * text;

    y.min(text - f64::from(MARK_THICK * scale)) as i32
}

/// Ползунок текста из `rows` рядов высотой `line` с верхом `top`.
pub fn thumb_at(
    height: usize,
    scale: f32,
    line: usize,
    (top, rows): (f64, usize),
) -> Option<(f64, f64)> {
    let height = height as f64;
    let page = height / line as f64;
    let last = (rows - 1) as f64;
    let length = (height * page / (last + page)).max(f64::from(THUMB_MIN * scale));

    (last > 0.0 && length < height).then(|| ((height - length) * top / last, length))
}

/// Прокрутка текста из `rows` рядов, после которой верх ползунка `thumb` встанет на высоту `y`.
pub fn thumb_path(y: f64, height: usize, (top, length): (f64, f64), rows: usize) -> f64 {
    let travel = height as f64 - length;
    let last = (rows - 1) as f64;

    (y.clamp(0.0, travel) - top) / travel * last
}
