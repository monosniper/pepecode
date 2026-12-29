//! Полоса прокрутки: места ползунка, отметок строки курсора и замечаний. У полосы прокрутки вбок
//! ширина и высота меняются местами: она лежит у нижнего края.

use crate::draw::geom::scaled;

/// Ширина полосы прокрутки у правого края редактора и ширина ползунка посередине неё.
const BAR_WIDTH: f32 = 14.0;
const THUMB_WIDTH: f32 = 6.0;
/// Отметки у правого края: толщина и длина отметки замечания.
pub const MARK_THICK: f32 = 2.0;
pub const PROBLEM_MARK: f32 = 4.0;
/// На сколько пикселей выше и ниже отметки замечания она ещё ловит указатель, при масштабе 1.
pub const MARK_REACH: f32 = 2.0;
/// Отступ отметки строки курсора от краёв полосы.
pub const CARET_MARK_INSET: f32 = 2.0;
/// Наименьшая длина ползунка.
const THUMB_MIN: f32 = 24.0;

/// Ширина полосы прокрутки в пикселях.
pub fn bar_width(scale: f32) -> usize {
    scaled(BAR_WIDTH, scale)
}

/// Левый край полосы прокрутки в редакторе шириной `width`.
pub fn bar_left(width: usize, scale: f32) -> usize {
    width.saturating_sub(bar_width(scale))
}

/// Левый и правый край ползунка в редакторе шириной `width`.
pub fn thumb_columns(width: usize, scale: f32) -> (usize, usize) {
    let left = bar_left(width, scale) + ((BAR_WIDTH - THUMB_WIDTH) * scale / 2.0) as usize;

    (
        left.min(width),
        (left + scaled(THUMB_WIDTH, scale)).min(width),
    )
}

/// Верх отметки ряда `row` из `rows` в области высотой `height`, если высота ряда - `line`.
pub fn mark_at((row, rows): (usize, usize), (height, line): (usize, usize), scale: f32) -> i32 {
    let height_px = height as f64;
    let visible_rows = height_px / line as f64;
    let total_rows = rows.saturating_sub(1) as f64 + visible_rows;
    let top = row as f64 / total_rows.max(1.0) * height_px;

    top.min(height_px - f64::from(MARK_THICK * scale)) as i32
}

/// Верх и длина ползунка, если в тексте `rows` рядов высотой `line`, а прокручен он до ряда `top`.
/// Верх за концом текста не выводит ползунок за полосу. `None` - прокручивать нечего.
pub fn thumb_at(
    (top, rows): (f64, usize),
    (height, line): (usize, usize),
    scale: f32,
) -> Option<(f64, f64)> {
    let height = height as f64;
    let visible_rows = height / line as f64;
    let last_row = (rows - 1) as f64;
    let length =
        (height * visible_rows / (last_row + visible_rows)).max(f64::from(THUMB_MIN * scale));

    (last_row > 0.0 && length < height)
        .then(|| ((height - length) * top.min(last_row) / last_row, length))
}

/// До какого ряда нужно прокрутить текст из `rows` рядов, чтобы верх ползунка встал на
/// высоту `y`.
pub fn thumb_path(y: f64, height: usize, (top, length): (f64, f64), rows: usize) -> f64 {
    let free_length = height as f64 - length;
    let last_row = (rows - 1) as f64;

    (y.clamp(0.0, free_length) - top) / free_length * last_row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumb_is_in_the_middle_of_the_bar() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let (left, right) = thumb_columns(100, scale);
            assert_eq!(left - bar_left(100, scale), 100 - right, "{scale}");
        }
    }
}
