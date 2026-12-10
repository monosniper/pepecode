//! Команды показанной вкладке: правится ли текст, применение команды и область просмотра за
//! курсором (доезд, страница, сдвиг вбок).

/// Что делать с областью просмотра после команды.
#[derive(Clone, Copy)]
pub(crate) enum ScrollAfter {
    /// Не трогать.
    Stay,
    /// Сразу сдвинуть так, чтобы курсор был виден.
    Reveal,
    /// Проехать доездом столько строк вместе с курсором.
    Glide(f64),
}

/// Сдвиг области просмотра размером `size` с началом `left`, после которого отрезок
/// от `start` до `end` виден целиком; отрезок длиннее области виден с начала.
pub(crate) fn reveal(start: f64, end: f64, left: f64, size: f64) -> f64 {
    if start < left {
        start - left
    } else if end > left + size {
        (end - size).min(start) - left
    } else {
        0.0
    }
}

/// Сдвиг области просмотра на `columns` символов от левого края `left` с остановкой на краях:
/// слева - начало строк, справа - `room`. Область, уже стоящая правее `room`, назад не дёргается.
pub(crate) fn slide(columns: f64, left: f64, room: f64) -> f64 {
    (left + columns).clamp(0.0, room.max(left)) - left
}

/// Сдвиг области просмотра из `rows` строк с верхом `top`: на `glide` строк, но не дальше
/// границ файла (последняя строка - `last`), и ещё настолько, чтобы строка `line` была видна
/// целиком.
pub(crate) fn follow_cursor(line: f64, top: f64, last: f64, rows: f64, glide: f64) -> f64 {
    let target = (top + glide).clamp(0.0, last);
    let reveal = if line < target {
        line - target
    } else if line + 1.0 > target + rows {
        line + 1.0 - rows - target
    } else {
        0.0
    };

    target + reveal - top
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_scrolls_only_as_far_as_the_line_needs() {
        let reveal = |line, top| follow_cursor(line, top, 100.0, 20.0, 0.0);

        assert_eq!(reveal(5.0, 10.0), -5.0);
        assert_eq!(reveal(10.0, 10.0), 0.0);
        assert_eq!(reveal(29.0, 10.0), 0.0);
        assert_eq!(reveal(30.0, 10.0), 1.0);
        assert_eq!(reveal(10.0, 10.5), -0.5);
        assert_eq!(reveal(30.0, 10.5), 0.5);
    }

    #[test]
    fn view_slides_only_as_far_as_the_longest_line_and_the_cursor_need() {
        assert_eq!(slide(5.0, 0.0, 100.0), 5.0);
        assert_eq!(slide(-5.0, 2.0, 100.0), -2.0);
        assert_eq!(slide(50.0, 80.0, 100.0), 20.0);
        // Строки короче окна: вправо некуда.
        assert_eq!(slide(5.0, 0.0, -30.0), 0.0);
        // Область уже правее конца строк (её привёл туда курсор): вправо нельзя, влево можно.
        assert_eq!(slide(5.0, 120.0, 100.0), 0.0);
        assert_eq!(slide(-5.0, 120.0, 100.0), -5.0);

        assert_eq!(reveal(3.0, 4.0, 10.0, 80.0), -7.0);
        assert_eq!(reveal(10.0, 11.0, 10.0, 80.0), 0.0);
        assert_eq!(reveal(89.0, 90.0, 10.0, 80.0), 0.0);
        assert_eq!(reveal(90.0, 91.0, 10.0, 80.0), 1.0);
        assert_eq!(reveal(0.0, 1.0, 10.5, 80.0), -10.5);
        // Вкладка шире полосы: видно её начало.
        assert_eq!(reveal(100.0, 300.0, 0.0, 150.0), 100.0);
    }

    #[test]
    fn follow_keeps_the_line_in_place_when_a_page_turns() {
        // Курсор и область просмотра сдвинулись на страницу: докручивать нечего.
        assert_eq!(follow_cursor(35.0, 10.0, 100.0, 20.0, 20.0), 20.0);
        // Курсор был за окном: доезд приводит к нему.
        assert_eq!(follow_cursor(80.0, 10.0, 100.0, 20.0, 20.0), 51.0);
    }

    #[test]
    fn follow_stops_the_page_at_the_file_edges() {
        assert_eq!(follow_cursor(100.0, 95.0, 100.0, 20.0, 20.0), 5.0);
        assert_eq!(follow_cursor(0.0, 2.0, 100.0, 20.0, -20.0), -2.0);
        // Область просмотра в конце файла, курсор далеко выше: страница вниз приводит к курсору.
        assert_eq!(follow_cursor(55.0, 999.0, 999.0, 45.0, 45.0), -944.0);
        // Область просмотра в начале файла, курсор далеко ниже: страница вверх приводит к курсору.
        assert_eq!(follow_cursor(455.0, 10.0, 999.0, 45.0, -45.0), 401.0);
    }
}
