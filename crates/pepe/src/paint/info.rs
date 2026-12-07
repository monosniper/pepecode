//! Подсказка о слове под указателем: ошибка в этом месте, текст докблока и код с подсветкой.

use super::{Canvas, Face, Painter, draw_tinted, line_height, text_height};
use crate::syntax::Span;

/// Наибольшее число строк подсказки: остальное обрезается.
const ROWS: usize = 20;
/// Ширина строки ошибки в знаках, после которой она переносится.
const WIDE: usize = 120;

/// Разбивает текст на строки не длиннее `room` знаков: по пробелам, а слово длиннее строки -
/// по знакам. Продолжение - с отступом первой строки, если он оставляет место словам.
pub fn wrap(text: &str, room: usize) -> Vec<String> {
    let room = room.max(1);
    let indent: Vec<char> = text
        .chars()
        .take_while(|sign| sign.is_whitespace())
        .collect();
    let indent = if indent.len() < room {
        indent
    } else {
        Vec::new()
    };
    let (mut lines, mut line) = (Vec::new(), Vec::<char>::new());
    for word in text.split_whitespace() {
        let mut word: Vec<char> = word.chars().collect();
        loop {
            let fresh = line.is_empty();
            let start = if fresh { indent.len() } else { line.len() + 1 };
            if start + word.len() <= room {
                match fresh {
                    true => line.extend(&indent),
                    false => line.push(' '),
                }
                line.extend(&word);
                break;
            }
            if !fresh {
                lines.push(line.drain(..).collect());
                continue;
            }
            line.extend(&indent);
            line.extend(word.drain(..room - indent.len()));
            lines.push(line.drain(..).collect());
        }
    }
    if !line.is_empty() {
        lines.push(line.into_iter().collect());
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
        canvas.framed(
            (left, left + width),
            top,
            height,
            theme.strong,
            theme.raised,
        );
        let (x, mut y) = (left + cell, top + (line / 4) as i32);
        let color = match error {
            Some((_, false)) => theme.warning,
            _ => theme.error,
        };
        for text in &wrapped {
            self.write(canvas, scale, Face::Code, text, (x, y), color);
            y += line as i32;
        }
        for row in rows.iter().take(shown) {
            let tint = row.code.then_some((row.colors, 0, &theme));
            let laid = super::labels::label(
                &mut self.labels,
                &mut self.fonts,
                Face::Code,
                row.text,
                scale,
            );
            let (fonts, glyphs) = (&mut self.fonts, &mut self.glyphs);
            draw_tinted(canvas, fonts, glyphs, laid, (x, y), theme.text, tint);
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
        assert_eq!(wrap("аб", 0), ["а", "б"]);
        assert_eq!(wrap("  a b", 3), ["  a", "  b"]);
        assert_eq!(wrap("  abcd", 4), ["  ab", "  cd"]);
    }
}
