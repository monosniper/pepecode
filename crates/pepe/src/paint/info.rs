//! Подсказка о слове под указателем: ошибка в этом месте, текст докблока и код с подсветкой.

use super::{Canvas, ERROR_COLOR, Painter, draw, draw_tinted, line_height, shape, text_height};
use crate::syntax::Span;

/// Наибольшее число строк подсказки: остальное обрезается.
const ROWS: usize = 20;
/// Ширина строки ошибки в знаках, после которой она переносится.
const WIDE: usize = 120;

/// Разбивает текст на строки не длиннее `room` знаков: по пробелам, а слово длиннее строки -
/// по знакам.
fn wrap(text: &str, room: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split(' ') {
        let mut word: Vec<char> = word.chars().collect();
        loop {
            let line = lines.last_mut().expect("строк всегда хотя бы одна");
            let length = line.chars().count();
            let gap = usize::from(length > 0);
            if length + gap + word.len() <= room {
                if gap == 1 {
                    line.push(' ');
                }
                line.extend(&word);
                break;
            }
            if length > 0 {
                lines.push(String::new());
                continue;
            }
            line.extend(&word[..room]);
            word.drain(..room);
            lines.push(String::new());
        }
    }

    lines
}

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
        // Длинная ошибка переносится по словам на ширину окна, но не шире `WIDE` знаков.
        let room = ((canvas.area.width as f32 / cell) as usize)
            .saturating_sub(4)
            .clamp(20, WIDE);
        let wrapped = error.map_or(Vec::new(), |(error, _)| wrap(error, room));
        let count = shown + wrapped.len();
        let widest = (rows.iter().take(shown).map(|row| row.text.chars().count()))
            .chain(wrapped.iter().map(|line| line.chars().count()))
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
        let color = match error {
            Some((_, false)) => super::WARNING_COLOR,
            _ => ERROR_COLOR,
        };
        for text in &wrapped {
            let laid = shape(&mut self.fonts, text, scale);
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                &laid,
                x,
                y,
                color,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_error_wraps_by_words_and_splits_long_words() {
        assert_eq!(wrap("раз два три", 7), ["раз два", "три"]);
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("коротко", 20), ["коротко"]);
    }
}
