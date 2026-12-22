//! Положение экрана после перехода к месту в файле.

/// Верхняя строка экрана после перехода к строке `row` файла из `rows` строк, когда видно
/// `visible_rows` строк, а верхняя сейчас `top`. `None` - прокручивать не нужно. С `is_centered`
/// строка встаёт в середину экрана всегда, без него - только если она не видна с запасом в четверть
/// экрана. За начало и конец файла экран не уходит.
pub fn landing_top(
    row: usize,
    rows: usize,
    visible_rows: usize,
    top: f64,
    is_centered: bool,
) -> Option<f64> {
    let (row, visible_rows) = (row as f64, visible_rows as f64);
    let margin = (visible_rows / 4.0).floor();
    if !is_centered && row >= top + margin && row <= top + visible_rows - 1.0 - margin {
        return None;
    }
    let last = (rows as f64 - visible_rows).max(0.0);
    let middle = (row - (visible_rows / 2.0).floor()).clamp(0.0, last);

    (middle != top).then_some(middle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jump_puts_the_line_in_the_middle_but_not_past_the_file_edges() {
        // На экране помещается 20 строк, в файле их 100.
        assert_eq!(landing_top(50, 100, 20, 0.0, true), Some(40.0));
        // Видимое место тоже встаёт в середину.
        assert_eq!(landing_top(5, 100, 20, 0.0, true), None);
        assert_eq!(landing_top(12, 100, 20, 0.0, true), Some(2.0));
        assert_eq!(landing_top(55, 100, 20, 40.0, true), Some(45.0));
        // У конца файла последняя строка остаётся внизу экрана.
        assert_eq!(landing_top(98, 100, 20, 0.0, true), Some(80.0));
        // Файл короче экрана не прокручивается.
        assert_eq!(landing_top(8, 10, 20, 0.0, true), None);
        assert_eq!(landing_top(8, 10, 20, 3.0, true), Some(0.0));
    }

    #[test]
    fn find_in_file_keeps_the_screen_while_the_place_is_well_visible() {
        assert_eq!(landing_top(12, 100, 20, 0.0, false), None);
        // Строка у края экрана или за ним переносится в середину.
        assert_eq!(landing_top(17, 100, 20, 0.0, false), Some(7.0));
        assert_eq!(landing_top(70, 100, 20, 0.0, false), Some(60.0));
    }
}
