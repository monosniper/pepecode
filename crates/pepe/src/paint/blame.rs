//! Колонка авторов строк слева от редактора.

use std::sync::Arc;

use pepe_core::Editor;

use super::{Area, Canvas, Face, Painter, line_height};
use crate::git::{Blames, date};

/// Отступы подписей от краёв колонки и между автором и датой.
const PAD: f32 = 6.0;

impl Painter {
    /// Рисует колонку авторов строк слева от редактора `editor`: у первой строки каждого куска
    /// одного коммита - автор и дата правки. `blames` - по записи на строку файла.
    pub fn authors(&mut self, canvas: &mut Canvas, scale: f32, blames: &Blames, editor: &Editor) {
        let top = editor.top();
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.background);
        let line_height = line_height(scale);
        let (first, hidden) = super::rows_from(top, line_height);
        let rows = (height + hidden).div_ceil(line_height);
        let pad = PAD * scale;
        let shown = (first..(first + rows).min(editor.rows())).map(|row| editor.line_at(row));
        for (place, line) in shown.enumerate() {
            let y = (place * line_height) as i32 - hidden as i32;
            if line == editor.cursor().line {
                canvas.fill(0.0, width as f32, y, line_height, theme.current);
            }
            let Some(Some(written)) = blames.get(line) else {
                continue;
            };
            // Строки того же коммита, что и строка выше, без подписи.
            let above = line.checked_sub(1).and_then(|above| blames.get(above));
            if above.is_some_and(|above| above.as_ref().is_some_and(|it| Arc::ptr_eq(it, written)))
            {
                continue;
            }
            let day = date(written.time);
            let day_width = self.measure(Face::Small, &day, scale);
            let day_left = width as f32 - pad - day_width;
            let day_top = Face::Small.centered(y, line_height, scale);
            self.write(
                canvas,
                scale,
                Face::Small,
                &day,
                (day_left, day_top),
                theme.dim,
            );
            let room = day_left - 2.0 * pad;
            let label = self.fit(Face::Caption, &written.label, room, scale);
            let at = (pad, Face::Caption.centered(y, line_height, scale));
            self.write(canvas, scale, Face::Caption, label, at, theme.dim);
        }
    }

    /// Подпись `text` начертанием `face`, укороченная с многоточием до ширины `room`.
    fn fit(&mut self, face: Face, text: &str, room: f32, scale: f32) -> String {
        if self.measure(face, text, scale) <= room {
            return text.to_owned();
        }
        let mut end = text.len();
        while end > 0 {
            end = text[..end].char_indices().last().map_or(0, |(at, _)| at);
            let short = format!("{}…", &text[..end]);
            if self.measure(face, &short, scale) <= room {
                return short;
            }
        }

        String::new()
    }
}
