//! Сдвиги области просмотра: как она следует за курсором после команды и как быстро прокручивается,
//! когда выделение мышью выходит за край текста.

/// Насколько сдвинуть область просмотра размером `view_size` с началом `view_start`, чтобы отрезок
/// от `start` до `end` был виден целиком. Если он длиннее области, видно его начало.
pub fn reveal(start: f64, end: f64, view_start: f64, view_size: f64) -> f64 {
    if start < view_start {
        start - view_start
    } else if end > view_start + view_size {
        (end - view_size).min(start) - view_start
    } else {
        0.0
    }
}

/// Насколько сдвинуть область из `visible_rows` строк с верхом `top`: на `page_shift` строк, но не
/// за границы файла (последняя строка - `last_line`), и ещё настолько, чтобы строка `line` была
/// видна целиком.
pub fn follow_caret(
    line: f64,
    top: f64,
    last_line: f64,
    visible_rows: f64,
    page_shift: f64,
) -> f64 {
    let shifted_top = (top + page_shift).clamp(0.0, last_line);
    let reveal_shift = if line < shifted_top {
        line - shifted_top
    } else if line + 1.0 > shifted_top + visible_rows {
        line + 1.0 - visible_rows - shifted_top
    } else {
        0.0
    };

    shifted_top + reveal_shift - top
}

/// Скорость автопрокрутки в строках или символах в секунду. `pointer` - место указателя на оси,
/// вдоль которой текст занимает отрезок от `start` до `end`, `unit` - размер строки или символа.
/// Внутри текста скорость нулевая, снаружи растёт с расстоянием до него.
pub fn drag_speed(pointer: f64, start: f64, end: f64, unit: f64) -> f64 {
    let distance = if pointer < start {
        pointer - start
    } else {
        (pointer - end).max(0.0)
    };
    if distance == 0.0 {
        return 0.0;
    }

    (10.0 + distance.abs() / unit * 15.0)
        .min(300.0)
        .copysign(distance)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_scrolls_only_as_far_as_the_line_needs() {
        let reveal = |line, top| follow_caret(line, top, 100.0, 20.0, 0.0);

        assert_eq!(reveal(5.0, 10.0), -5.0);
        assert_eq!(reveal(10.0, 10.0), 0.0);
        assert_eq!(reveal(29.0, 10.0), 0.0);
        assert_eq!(reveal(30.0, 10.0), 1.0);
        assert_eq!(reveal(10.0, 10.5), -0.5);
        assert_eq!(reveal(30.0, 10.5), 0.5);
    }

    #[test]
    fn follow_keeps_the_line_in_place_when_a_page_turns() {
        // Курсор и область просмотра сдвинулись на страницу: докручивать нечего.
        assert_eq!(follow_caret(35.0, 10.0, 100.0, 20.0, 20.0), 20.0);
        // Курсор был за окном: плавная прокрутка приводит к нему.
        assert_eq!(follow_caret(80.0, 10.0, 100.0, 20.0, 20.0), 51.0);
    }

    #[test]
    fn follow_stops_the_page_at_the_file_edges() {
        assert_eq!(follow_caret(100.0, 95.0, 100.0, 20.0, 20.0), 5.0);
        assert_eq!(follow_caret(0.0, 2.0, 100.0, 20.0, -20.0), -2.0);
        // Область просмотра в конце файла, курсор далеко выше: страница вниз приводит к курсору.
        assert_eq!(follow_caret(55.0, 999.0, 999.0, 45.0, 45.0), -944.0);
        // Область просмотра в начале файла, курсор далеко ниже: страница вверх приводит к курсору.
        assert_eq!(follow_caret(455.0, 10.0, 999.0, 45.0, -45.0), 401.0);
    }

    #[test]
    fn drag_speed_grows_with_the_distance_beyond_the_text() {
        let speed = |y| drag_speed(y, 0.0, 660.0, 22.0);

        assert_eq!(speed(0.0), 0.0);
        assert_eq!(speed(659.0), 0.0);
        assert_eq!(speed(660.0), 0.0);
        assert_eq!(speed(682.0), 25.0);
        assert_eq!(speed(-22.0), -25.0);
        assert_eq!(speed(-44.0), -40.0);
        assert_eq!(speed(1e6), 300.0);
        // Прокрутка вбок: текст лежит между номерами строк (60) и полосой прокрутки (700), символ -
        // 8 пикселей.
        assert_eq!(drag_speed(52.0, 60.0, 700.0, 8.0), -25.0);
        assert_eq!(drag_speed(60.0, 60.0, 700.0, 8.0), 0.0);
        assert_eq!(drag_speed(708.0, 60.0, 700.0, 8.0), 25.0);
    }
}
