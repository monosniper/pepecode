//! Подсказка о слове под указателем: ошибка в этом месте, текст докблока и код с подсветкой.

use super::{Canvas, ERROR_COLOR, Painter, draw, draw_tinted, line_height, shape, text_height};
use crate::syntax::Span;

/// Наибольшее число строк подсказки: остальное обрезается.
const ROWS: usize = 20;

/// Строка подсказки: текст, цвета подсветки и код ли это.
pub struct InfoRow<'a> {
    pub text: &'a str,
    pub colors: &'a [Span],
    pub code: bool,
}

impl Painter {
    /// Рисует подсказку под словом, левый нижний угол которого - `at`, а если снизу не хватает
    /// места - над ним. Ошибка `error` стоит первой строкой.
    pub fn info(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        at: (f64, f64),
        rows: &[InfoRow],
        error: Option<(&str, bool)>,
    ) {
        let theme = self.theme;
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let shown = rows.len().min(ROWS);
        let count = shown + usize::from(error.is_some());
        let widest = (rows.iter().take(shown).map(|row| row.text.chars().count()))
            .chain(error.map(|(error, _)| error.chars().count()))
            .max()
            .unwrap_or(0);
        let width = ((widest + 2) as f32 * cell).min(canvas.area.width as f32);
        let height = count * line + line / 2;
        let left = (at.0 as f32).min(canvas.area.width as f32 - width).max(0.0);
        let bottom = text_height(canvas.area.height, scale) as i32;
        let below = at.1 as i32 + 2;
        let top = if below + height as i32 <= bottom {
            below
        } else {
            (at.1 as i32 - line as i32 - height as i32 - 2).max(0)
        };
        canvas.fill(
            left - 1.0,
            left + width + 1.0,
            top - 1,
            height + 2,
            theme.dim,
        );
        canvas.fill(left, left + width, top, height, theme.chrome);
        let (x, mut y) = (left + cell, top + (line / 4) as i32);
        if let Some((error, red)) = error {
            let laid = shape(&mut self.fonts, error, scale);
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                &laid,
                x,
                y,
                if red {
                    ERROR_COLOR
                } else {
                    super::WARNING_COLOR
                },
            );
            y += line as i32;
        }
        for row in rows.iter().take(shown) {
            let laid = shape(&mut self.fonts, row.text, scale);
            let tint = row.code.then_some((row.colors, 0, &theme.syntax));
            let (fonts, glyphs) = (&mut self.fonts, &mut self.glyphs);
            draw_tinted(canvas, fonts, glyphs, &laid, (x, y), theme.text, tint);
            y += line as i32;
        }
    }
}
