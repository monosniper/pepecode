//! Окошко поиска по проекту посреди редактора: строка ввода и список найденных строк.

use super::{Area, Canvas, Hover, Painter, blend, chrome::label, draw, line_height, text_height};

/// Наибольшая ширина окошка в ячейках и поля окошка от краёв редактора в строках.
const WIDTH: usize = 120;
const MARGIN: usize = 2;
/// Строки над списком: заголовок, строка ввода, промежуток.
const HEAD: usize = 3;

/// Строка списка: найденный текст, где в нём найденное (в символах) и подпись файла.
pub struct Row<'a> {
    pub text: &'a str,
    pub found: (usize, usize),
    pub file: String,
}

/// Где стоит окошко: левый край, верх, ширина и сколько строк списка помещается.
pub struct Frame {
    pub left: f32,
    pub top: i32,
    pub width: f32,
    pub rows: usize,
}

impl Painter {
    /// Место окошка в редакторе `area`.
    pub fn finder_frame(&mut self, scale: f32, area: Area) -> Frame {
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let columns = ((area.width as f32 / cell) as usize)
            .saturating_sub(4)
            .min(WIDTH);
        let width = columns as f32 * cell;
        let lines = text_height(area.height, scale) / line;
        let rows = lines.saturating_sub(2 * MARGIN + HEAD + 1).max(1);

        Frame {
            left: ((area.width as f32 - width) / 2.0).max(0.0),
            top: (MARGIN * line) as i32,
            width,
            rows,
        }
    }

    /// Строка списка (её номер среди видимых) под точкой `point` редактора; `None` - мимо
    /// списка, `Some(None)` - в окошке, но не на строке.
    pub fn finder_at(
        &mut self,
        point: (f64, f64),
        scale: f32,
        area: Area,
    ) -> Option<Option<usize>> {
        let frame = self.finder_frame(scale, area);
        let line = line_height(scale) as f64;
        let (left, top) = (f64::from(frame.left), f64::from(frame.top));
        let height = (HEAD + frame.rows + 1) as f64 * line;
        let inside = point.0 >= left
            && point.0 < left + f64::from(frame.width)
            && point.1 >= top
            && point.1 < top + height;
        if !inside {
            return None;
        }
        let row = ((point.1 - top) / line) as usize;

        Some(row.checked_sub(HEAD).filter(|&row| row < frame.rows))
    }

    /// Рисует окошко: `title` и `status` в заголовке, набранное `text`, строки `rows` начиная
    /// с `top`, выбранная `picked`.
    #[allow(clippy::too_many_arguments)]
    pub fn finder(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (title, status): (&str, &str),
        text: &str,
        rows: &[Row],
        top: usize,
        picked: usize,
    ) {
        let theme = self.theme;
        let frame = self.finder_frame(scale, canvas.area);
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let (left, right) = (frame.left, frame.left + frame.width);
        let height = (HEAD + frame.rows + 1) * line;
        canvas.fill(
            left - 1.0,
            right + 1.0,
            frame.top - 1,
            height + 2,
            theme.dim,
        );
        canvas.fill(left, right, frame.top, height, theme.chrome);
        let y = |row: usize| frame.top + (row * line) as i32;
        let x = left + cell;
        // Заголовок и состояние поиска справа.
        let laid = label(&mut self.labels, &mut self.fonts, title, scale);
        draw(
            canvas,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            x,
            y(0),
            theme.text,
        );
        let laid = label(&mut self.labels, &mut self.fonts, status, scale);
        let aside = right - laid.width - cell;
        draw(
            canvas,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            aside,
            y(0),
            theme.dim,
        );
        // Строка ввода с курсором в конце.
        canvas.round(
            (x - cell / 2.0, right - cell / 2.0),
            y(1),
            line,
            4.0 * scale,
            theme.background,
        );
        let laid = label(&mut self.labels, &mut self.fonts, text, scale);
        let caret = x + laid.width;
        draw(
            canvas,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            x,
            y(1),
            theme.text,
        );
        canvas.fill(caret, caret + scale.max(1.0), y(1), line, theme.cursor);
        for (place, row) in rows.iter().skip(top).take(frame.rows).enumerate() {
            let (index, top) = (top + place, y(HEAD + place));
            if index == picked {
                canvas.fill(left, right, top, line, theme.selection);
            } else if self.hover == Hover::Line(index) {
                canvas.fill(
                    left,
                    right,
                    top,
                    line,
                    blend(theme.chrome, theme.selection, 110),
                );
            }
            // Подпись файла справа, текст строки - сколько поместится левее неё.
            let laid = label(&mut self.labels, &mut self.fonts, row.file.as_str(), scale);
            let file = right - laid.width - cell;
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                file,
                top,
                theme.dim,
            );
            let room = (((file - x) / cell) as usize).saturating_sub(2);
            let shown: String = row.text.chars().take(room).collect();
            let (from, to) = (row.found.0.min(room), row.found.1.min(room));
            if to > from {
                canvas.fill(
                    x + from as f32 * cell,
                    x + to as f32 * cell,
                    top,
                    line,
                    theme.found,
                );
            }
            let laid = label(&mut self.labels, &mut self.fonts, shown, scale);
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                x,
                top,
                theme.text,
            );
        }
    }
}
