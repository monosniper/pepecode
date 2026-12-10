//! Команды показанной вкладке: правится ли текст, применение команды и область просмотра за
//! курсором (доезд, страница, сдвиг вбок).

use std::time::Instant;

use pepe_core::Command;
use softbuffer::Surface;

use crate::paint;
use crate::{
    app::App,
    editor::layout::{pane, rows, scale},
    viewers,
};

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

impl App {
    /// `apply` там, где итог не нужен: движения курсора и клавиши правки, отказ которых молчит.
    pub(crate) fn apply_silently(&mut self, command: Command, follow: ScrollAfter) {
        let _ = self.apply(command, follow);
    }

    /// Правится ли текст показанной вкладки: есть вкладка текста (не стенограмма чата), нет
    /// экрана настроек и вопроса о файле - ответ на него о нынешнем тексте.
    pub(crate) fn editable(&self) -> bool {
        let Some(editor) = self.tabs.shown() else {
            return false;
        };
        let path = editor.buffer().path();

        !self.chrome.setup_shown()
            && self.question().is_none()
            && !crate::chat::chats::is_script(path)
            && viewers::ViewKind::of(path).edits_text()
    }

    /// Строк на страницу: в предпросмотре поиска по проекту - его высота, иначе - редактора.
    pub(crate) fn page_rows(&mut self) -> Option<usize> {
        let view = self.peek_view();
        self.page_rows_in(view)
    }

    /// Строк на страницу при уже найденной области предпросмотра `view`.
    pub(crate) fn page_rows_in(&self, view: Option<(usize, usize)>) -> Option<usize> {
        view.map(|view| view.0).or_else(|| {
            let window = self.surface.as_ref()?.window();
            Some(rows(window, self.split))
        })
    }

    /// Применяет команду к показанной вкладке и ведёт область просмотра за курсором. Начатое
    /// движение прерывается, предупреждение в строке статуса гаснет. Возвращает, изменился
    /// ли текст.
    #[must_use]
    pub(crate) fn apply(&mut self, command: Command, follow: ScrollAfter) -> bool {
        // Под модалкой настроек текст не правится и не движется.
        if self.chrome.setup_shown() || (command.changes_text() && !self.editable()) {
            return false;
        }
        // В предпросмотре поиска по проекту курсор следует за областью предпросмотра.
        let view = self.peek_view();
        let page = self.page_rows_in(view).unwrap_or(1);
        // Без окна (в тестах) команда применяется без следования области просмотра.
        let window = self.surface.as_ref().map(Surface::window);
        let Some(editor) = self.tabs.list.get_mut(self.tabs.active) else {
            return false;
        };
        let noticed = self.guard.acted() | self.notice.take().is_some();
        self.tabs.closing.clear();
        // Команда меняет текст под неподвижным указателем: протяжка, продолженная после неё,
        // выделила бы не то, что пользователь тянул.
        self.mouse.stop_dragging();
        self.tabs.scroller.stop();
        self.tabs.horizontal_scroller.stop();
        self.tabs.scroll_target = None;
        self.blink.restart();
        let (before, caret) = (editor.state(), editor.cursor());
        let changed = editor.apply(command);
        let moved = editor.cursor() != caret;
        let edited = editor.state() != before;
        let shift = |glide| {
            follow_cursor(
                editor.row_at(editor.cursor()) as f64,
                editor.top(),
                (editor.rows() - 1) as f64,
                page as f64,
                glide,
            )
        };
        let scrolled = match (follow, window) {
            (ScrollAfter::Stay, _) | (_, None) => false,
            (ScrollAfter::Reveal, Some(_)) => {
                let shift = shift(0.0);

                editor.apply(Command::Scroll(shift))
            }
            (ScrollAfter::Glide(lines), Some(_)) => {
                let shift = shift(lines);
                self.tabs.scroller.push(shift, Instant::now());

                shift != 0.0
            }
        };
        // По горизонтали область просмотра встаёт к курсору сразу.
        let slid = match window {
            Some(window) if !matches!(follow, ScrollAfter::Stay) => {
                let scale = scale(window, self.split);
                let width = view.map_or(pane(window, self.split).width, |view| view.1);
                let columns = self.painter.text_columns(width, scale, editor);
                let column = paint::cursor_column(editor);
                let shift = reveal(column, column + 1.0, editor.left(), columns);

                editor.apply(Command::Shift(shift))
            }
            _ => false,
        };
        if let Some(window) = window
            && (changed || scrolled || slid || noticed)
        {
            window.request_redraw();
        }
        if edited {
            self.text_changed(self.tabs.active);
            self.find_edited();
        }
        if edited || moved {
            self.signature_moved();
        }

        edited
    }

    /// Сдвигает область просмотра вкладки `tab` по горизонтали на `columns` символов: не левее
    /// начала строк и не правее конца самой длинной строки файла. Возвращает, сдвинулась ли она.
    pub(crate) fn slide(&mut self, tab: usize, columns: f64) -> bool {
        let Some((area, scale)) = self.sheet(tab) else {
            return false;
        };
        let Some(editor) = self.tabs.list.get_mut(tab) else {
            return false;
        };
        let longest = editor.buffer().longest_line();
        let visible = self.painter.text_columns(area.width, scale, editor);
        let shift = slide(columns, editor.left(), longest as f64 - visible);

        editor.apply(Command::Shift(shift))
    }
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
