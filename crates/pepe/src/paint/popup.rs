//! Всплывающий список у точки редактора: меню, места, дополнение.

use super::{
    Area, Canvas, Face, Painter, Rect, chrome::ICON_CELLS, icons, line_height, text_height,
};

/// Сколько строк всплывающего списка видно сразу: длинный список листается.
pub const POPUP_ROWS: usize = 15;

/// Ширина всплывающего списка в знаках: самая длинная подпись вместе с пояснением.
pub fn widest<L: AsRef<str>, H: AsRef<str>>(rows: &[(L, H)]) -> usize {
    (rows.iter())
        .map(|(label, hint)| label.as_ref().chars().count() + hint.as_ref().chars().count())
        .max()
        .unwrap_or(0)
}

/// Всплывающий список для отрисовки.
pub struct PopupView<'a, L, H> {
    /// Точка, у которой стоит список.
    pub at: (f64, f64),
    /// Прокрутка в строках, дробная.
    pub scrolled: f64,
    /// Подпись и пояснение строк.
    pub rows: &'a [(L, H)],
    /// Ширина самой широкой строки в знаках.
    pub widest: usize,
    /// Выделенная строка.
    pub picked: usize,
    /// Строки - файлы: со значком типа.
    pub files: bool,
    /// Подсвеченные знаки строк.
    pub marks: &'a [Vec<usize>],
}

impl Painter {
    /// Левый верхний угол и ширина всплывающего списка строк `rows` (подпись и пояснение справа)
    /// у точки `at` в области `area`: список целиком остаётся внутри области.
    fn popup_place(
        &mut self,
        at: (f64, f64),
        scale: f32,
        (count, widest): (usize, usize),
        area: Area,
        files: bool,
    ) -> Rect {
        let cell = self.cell_width(scale);
        let icon = if files { ICON_CELLS } else { 0 };
        let width = (widest + 5 + icon) as f32 * cell;
        let height = count.min(POPUP_ROWS) * line_height(scale);
        let left = (at.0 as f32).min(area.width as f32 - width).max(0.0);
        let top = (at.1 as i32)
            .min(text_height(area.height, scale) as i32 - height as i32)
            .max(0);

        Rect {
            left,
            top,
            width,
            height,
        }
    }

    /// Строка всплывающего списка, открытого у точки `at`, под точкой `point`.
    pub fn popup_row(
        &mut self,
        point: (f64, f64),
        (at, scrolled): ((f64, f64), f64),
        scale: f32,
        size: (usize, usize),
        area: Area,
        files: bool,
    ) -> Option<usize> {
        let place = self.popup_place(at, scale, size, area, files);
        let line = line_height(scale) as f64;
        let row = ((point.1 - f64::from(place.top)) / line + scrolled) as usize;

        (place.contains(point) && row < size.0).then_some(row)
    }

    /// Рисует всплывающий список `view`. Видно не больше `POPUP_ROWS` строк.
    pub fn popup<L: AsRef<str>, H: AsRef<str>>(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        view: PopupView<L, H>,
    ) {
        let PopupView {
            at,
            scrolled,
            rows,
            widest,
            picked,
            files,
            marks,
        } = view;
        let theme = self.theme;
        let Rect {
            left, top, width, ..
        } = self.popup_place(at, scale, (rows.len(), widest), canvas.area, files);
        let (line_height, cell) = (line_height(scale), self.cell_width(scale));
        let height = rows.len().min(POPUP_ROWS) * line_height;
        canvas.framed(
            (left, left + width),
            top,
            height,
            theme.strong,
            theme.raised,
        );
        // Строки - в части под рамкой: сдвинутая на долю строки за её края не выходит.
        let (first, hidden) = super::rows_from(scrolled, line_height);
        let hidden = hidden as i32;
        let mut part = canvas.part(0, top.max(0) as usize, canvas.area.width, height);
        let canvas = &mut part;
        let shown = rows.iter().enumerate().skip(first).take(POPUP_ROWS + 1);
        for (row, (text, hint)) in shown {
            let (text, hint) = (text.as_ref(), hint.as_ref());
            let y = ((row - first) * line_height) as i32 - hidden;
            if row == picked {
                canvas.fill(left, left + width, y, line_height, theme.picked);
            }
            // Строка о месте в файле ("путь:строка") начинается со значка типа файла.
            let mut start = left + cell;
            if files {
                let path = text.rsplit_once(':').map_or(text, |(path, _)| path);
                let sign = icons::file(path.rsplit('/').next().unwrap_or(path));
                self.sign(canvas, scale, sign, start, y, theme.dim);
                start += ICON_CELLS as f32 * cell;
            }
            // Буквы, совпавшие с быстрым поиском, - на подложке.
            for &mark in marks.get(row).map(Vec::as_slice).unwrap_or_default() {
                let x = start + mark as f32 * cell;
                canvas.fill(x, x + cell, y, line_height, theme.found);
            }
            self.write(canvas, scale, Face::Code, text, (start, y), theme.text);
            let aside = left + width - (hint.chars().count() + 1) as f32 * cell;
            self.write(canvas, scale, Face::Code, hint, (aside, y), theme.dim);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_row_follows_the_fractional_scroll() {
        let mut painter = Painter::new();
        let area = Area {
            left: 0,
            top: 0,
            width: 800,
            height: 600,
        };
        let rows: Vec<(String, &str)> = (0..40).map(|row| (format!("строка {row}"), "")).collect();
        let size = (rows.len(), widest(&rows));
        let line = line_height(1.0) as f64;
        let at = (100.0, 50.0);
        let mut row = |y: f64, scrolled| {
            painter.popup_row((120.0, y), (at, scrolled), 1.0, size, area, false)
        };
        assert_eq!(row(50.0 + 0.5 * line, 0.0), Some(0));
        assert_eq!(row(50.0 + 2.5 * line, 0.0), Some(2));
        // Прокрутка на полторы строки: под той же точкой - строка на полторы ниже.
        assert_eq!(row(50.0 + 0.2 * line, 1.5), Some(1));
        assert_eq!(row(50.0 + 0.6 * line, 1.5), Some(2));
        // Над списком и левее - мимо.
        assert_eq!(row(40.0, 0.0), None);
        assert_eq!(
            painter.popup_row((10.0, 60.0), (at, 0.0), 1.0, size, area, false),
            None
        );
    }
}
