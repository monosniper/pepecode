//! Колонка авторов строк слева от редактора.

use pepe_core::Editor;

use super::{Area, Canvas, Painter, line_height, text_height};
use crate::git::{Blame, date};

impl Painter {
    /// Рисует колонку авторов строк слева от редактора `editor`:
    /// у каждой строки - дата последней правки и автор. `blames` - по записи на строку файла.
    pub fn authors(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        blames: &[Option<Blame>],
        editor: &Editor,
    ) {
        let top = editor.top();
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let (line_height, cell) = (line_height(scale), self.cell_width(scale));
        let offset = (top * line_height as f64).round() as usize;
        let (first, hidden) = (offset / line_height, offset % line_height);
        let rows = (text_height(height, scale) + hidden).div_ceil(line_height);
        let fit = ((width as f32 / cell) as usize).saturating_sub(2);
        let shown = (first..(first + rows).min(editor.rows())).map(|row| editor.line_at(row));
        for (place, line) in shown.enumerate() {
            let Some(Some(written)) = blames.get(line) else {
                continue;
            };
            let text = format!("{} {}", date(written.time), written.author);
            let text: String = text.chars().take(fit).collect();
            let y = (place * line_height) as i32 - hidden as i32;
            self.write(canvas, scale, &text, (cell, y), theme.dim);
        }
        // Под колонкой продолжается строка статуса.
        let status = text_height(height, scale);
        canvas.fill(
            0.0,
            width as f32,
            status as i32,
            height - status,
            theme.chrome,
        );
    }
}
