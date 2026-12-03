//! Вкладка архива: заголовок, строка о содержимом, кнопка распаковки и список файлов.

use super::{Area, Canvas, Hover, Painter, blend, chrome::label, draw, line_height, text_height};

/// Строка, с которой начинается список файлов: под заголовком, строкой о содержимом и кнопкой.
const LIST: usize = 5;

impl Painter {
    /// Сколько строк списка помещается в области `area`.
    pub fn archive_rows(&mut self, area: Area, scale: f32) -> usize {
        let line = line_height(scale);

        (text_height(area.height, scale) / line).saturating_sub(LIST + 1)
    }

    /// Прямоугольник кнопки распаковки с подписью `label`: левый край, верх, ширина, высота.
    fn unpack_place(&mut self, scale: f32, label: &str) -> (f32, i32, f32, usize) {
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let width = (label.chars().count() + 4) as f32 * cell;

        (
            2.0 * cell,
            (3 * line - line / 4) as i32,
            width,
            line + line / 2,
        )
    }

    /// Указатель на кнопке распаковки.
    pub fn archive_button(
        &mut self,
        point: (f64, f64),
        area: Area,
        scale: f32,
        label: &str,
    ) -> bool {
        let (left, top, width, height) = self.unpack_place(scale, label);
        let (x, y) = (point.0 - area.left as f64, point.1 - area.top as f64);

        x >= f64::from(left)
            && x < f64::from(left + width)
            && y >= f64::from(top)
            && y < f64::from(top) + height as f64
    }

    /// Рисует вкладку архива `title`: строка `summary`, кнопка `button`, файлы `entries` (путь
    /// и размер), прокрученные до `top` строк.
    #[allow(clippy::too_many_arguments)]
    pub fn archive(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (title, summary, button): (&str, &str, &str),
        entries: &[(String, u64)],
        top: f64,
        size: impl Fn(u64) -> String,
    ) {
        let theme = self.theme;
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let height = text_height(canvas.area.height, scale);
        let width = canvas.area.width;
        canvas.fill(0.0, width as f32, 0, height, theme.background);
        let x = 2.0 * cell;
        let laid = label(&mut self.labels, &mut self.fonts, title, scale);
        draw(
            canvas,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            x,
            (line / 2) as i32,
            theme.text,
        );
        let laid = label(&mut self.labels, &mut self.fonts, summary, scale);
        let y = (line / 2 + line) as i32;
        draw(
            canvas,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            x,
            y,
            theme.dim,
        );
        // Кнопка: под указателем ярче.
        let (left, top_at, button_width, button_height) = self.unpack_place(scale, button);
        let lit = self.hover == Hover::Unpack;
        let fill = match lit {
            true => blend(theme.selection, theme.text, 40),
            false => theme.selection,
        };
        canvas.round(
            (left, left + button_width),
            top_at,
            button_height,
            4.0 * scale,
            fill,
        );
        let laid = label(&mut self.labels, &mut self.fonts, button, scale);
        let middle = top_at + (button_height - line) as i32 / 2;
        draw(
            canvas,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            left + 2.0 * cell,
            middle,
            theme.text,
        );
        // Список файлов: размер справа, путь слева.
        let from = LIST * line;
        let rows = height.saturating_sub(from);
        let mut part = canvas.part(0, from, width, rows);
        let offset = (top * line as f64).round() as usize;
        let (first, hidden) = (offset / line, offset % line);
        for (row, (path, bytes)) in entries.iter().enumerate().skip(first).take(rows / line + 2) {
            let y = ((row - first) * line) as i32 - hidden as i32;
            let shown = size(*bytes);
            let laid = label(&mut self.labels, &mut self.fonts, shown, scale);
            let aside = width as f32 - laid.width - 2.0 * cell;
            draw(
                &mut part,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                aside,
                y,
                theme.dim,
            );
            let laid = label(&mut self.labels, &mut self.fonts, path.as_str(), scale);
            draw(
                &mut part,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                x,
                y,
                theme.text,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_card_is_drawn_and_its_button_is_hit() {
        let mut painter = Painter::new();
        let mut pixels = vec![0; 600 * 400];
        let mut canvas = crate::paint::tests::whole(&mut pixels, 600);
        let entries = [("src/a.txt".to_owned(), 5), ("b.txt".to_owned(), 2048)];
        let texts = ("Архив ZIP · a.zip", "файлов: 2", "Распаковать в папку a/");
        painter.archive(&mut canvas, 1.0, texts, &entries, 0.0, |bytes| {
            bytes.to_string()
        });
        assert!(pixels.iter().any(|&pixel| pixel != pixels[0]));
        let area = Area {
            left: 0,
            top: 0,
            width: 600,
            height: 400,
        };
        let (left, top, ..) = painter.unpack_place(1.0, texts.2);
        let inside = (f64::from(left) + 5.0, f64::from(top) + 5.0);
        assert!(painter.archive_button(inside, area, 1.0, texts.2));
        assert!(!painter.archive_button((1.0, 1.0), area, 1.0, texts.2));
    }
}
