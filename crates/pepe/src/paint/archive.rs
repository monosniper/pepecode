//! Вкладка архива: заголовок, строка о содержимом, кнопка распаковки и список файлов.

use super::{Area, Canvas, Face, Hover, Painter, Rect, line_height, text_height};

/// Строка, с которой начинается список файлов: под заголовком, строкой о содержимом и кнопкой.
const LIST: usize = 5;

/// Сколько строк списка архива помещается в области `area`.
pub fn archive_rows(area: Area, scale: f32) -> usize {
    let line = line_height(scale);

    (text_height(area.height, scale) / line).saturating_sub(LIST + 1)
}

impl Painter {
    /// Кнопка распаковки с подписью `label`.
    fn unpack_place(&mut self, scale: f32, label: &str) -> Rect {
        let (cell, line) = (self.cell_width(scale), line_height(scale));

        Rect {
            left: 2.0 * cell,
            top: (3 * line - line / 4) as i32,
            width: (label.chars().count() + 4) as f32 * cell,
            height: line + line / 2,
        }
    }

    /// Указатель на кнопке распаковки.
    pub fn archive_button(&mut self, point: (f64, f64), scale: f32, label: &str) -> bool {
        // Точка - от левого верхнего угла области редактора, как и место кнопки.
        self.unpack_place(scale, label).contains(point)
    }

    /// Рисует вкладку архива `title`: строка `summary`, кнопка `button`, файлы `entries` (путь
    /// и подпись размера), прокрученные до `top` строк.
    pub fn archive(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (title, summary, button): (&str, &str, &str),
        entries: &[(String, String)],
        top: f64,
    ) {
        let theme = self.theme;
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let height = text_height(canvas.area.height, scale);
        let width = canvas.area.width;
        canvas.fill(0.0, width as f32, 0, height, theme.background);
        let x = 2.0 * cell;
        self.write(
            canvas,
            scale,
            Face::Code,
            title,
            (x, (line / 2) as i32),
            theme.text,
        );

        let y = (line / 2 + line) as i32;
        self.write(canvas, scale, Face::Code, summary, (x, y), theme.dim);
        // Кнопка: под указателем ярче.
        let Rect {
            left,
            top: top_at,
            width: button_width,
            height: button_height,
        } = self.unpack_place(scale, button);
        let lit = self.hover == Hover::Unpack;
        let fill = match lit {
            true => theme.active,
            false => theme.selection,
        };
        canvas.round(
            (left, left + button_width),
            top_at,
            button_height,
            4.0 * scale,
            fill,
        );

        let middle = top_at + (button_height - line) as i32 / 2;
        self.write(
            canvas,
            scale,
            Face::Code,
            button,
            (left + 2.0 * cell, middle),
            theme.text,
        );
        // Список файлов: размер справа, путь слева.
        let from = LIST * line;
        let rows = height.saturating_sub(from);
        let mut part = canvas.part(0, from, width, rows);
        let (first, hidden) = super::rows_from(top, line);
        for (row, (path, shown)) in entries.iter().enumerate().skip(first).take(rows / line + 2) {
            let y = ((row - first) * line) as i32 - hidden as i32;
            let text_width = self.measure(Face::Code, shown, scale);
            let aside = width as f32 - text_width - 2.0 * cell;
            self.write(&mut part, scale, Face::Code, shown, (aside, y), theme.dim);
            self.write(
                &mut part,
                scale,
                Face::Code,
                path.as_str(),
                (x, y),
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
        let entries = [
            ("src/a.txt".to_owned(), "5 Б".to_owned()),
            ("b.txt".to_owned(), "2.0 КБ".to_owned()),
        ];
        let texts = ("Архив ZIP · a.zip", "файлов: 2", "Распаковать в папку a/");
        painter.archive(&mut canvas, 1.0, texts, &entries, 0.0);
        assert!(pixels.iter().any(|&pixel| pixel != pixels[0]));
        let Rect { left, top, .. } = painter.unpack_place(1.0, texts.2);
        let inside = (f64::from(left) + 5.0, f64::from(top) + 5.0);
        assert!(painter.archive_button(inside, 1.0, texts.2));
        assert!(!painter.archive_button((1.0, 1.0), 1.0, texts.2));
    }
}
