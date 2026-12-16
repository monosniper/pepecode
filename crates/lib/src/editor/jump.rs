//! Переходы к месту: как идти к месту и куда встаёт экран.

/// Верх экрана после перехода к строке `row` файла в `rows` строк при экране в `page` строк
/// и верхе `top`; `None` - экран остаётся. С `center` строка встаёт в середину, без него - только
/// если её не видно целиком с запасом в четверть экрана. У начала и конца файла экран не уходит
/// за край: первая строка не ниже верха, последняя не выше низа.
pub fn landing_top(row: usize, rows: usize, page: usize, top: f64, center: bool) -> Option<f64> {
    let (row, page) = (row as f64, page as f64);
    let edge = (page / 4.0).floor();
    if !center && row >= top + edge && row <= top + page - 1.0 - edge {
        return None;
    }
    let last = (rows as f64 - page).max(0.0);
    let middle = (row - (page / 2.0).floor()).clamp(0.0, last);

    (middle != top).then_some(middle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jump_puts_the_line_in_the_middle_but_not_past_the_file_edges() {
        // Экран в 20 строк, файл в 100.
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
        // У края экрана и за ним - в середину.
        assert_eq!(landing_top(17, 100, 20, 0.0, false), Some(7.0));
        assert_eq!(landing_top(70, 100, 20, 0.0, false), Some(60.0));
    }
}
