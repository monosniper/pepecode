//! Подсказка о слове под указателем: ошибка в этом месте, текст докблока и код с подсветкой.

use super::{Canvas, Face, Painter, Rect, draw_tinted, float::Lift, icons, size};
use crate::syntax::Span;

/// Строка подсказки: текст, цвета подсветки и код ли это.
pub struct InfoRow<'a> {
    pub text: &'a str,
    pub colors: &'a [Span],
    pub code: bool,
}

/// Подсказка при масштабе 1 (`pc-hovercard`): наибольшая и наименьшая ширина, поля, высота
/// строки замечания, отступ от слова.
const WIDTH: f32 = 580.0;
const NARROW: f32 = 280.0;
const PAD: (f32, f32) = (8.0, 12.0);
const DIAG_LINE: f32 = 20.0;
const AWAY: f32 = 4.0;
/// Больше стольких строк подсказка не показывает.
const LINES: usize = 24;

/// Часть подсказки: замечание (перенесённые строки), код или текст (перенесённые строки).
enum Part<'a> {
    Diag(Vec<String>),
    Code(Vec<&'a InfoRow<'a>>),
    Doc(Vec<String>),
}

impl Painter {
    /// Переносит `text` начертанием `face` по словам на строки не шире `room`: ширины слов
    /// измерены; слово шире строки остаётся целым.
    fn wrap_measured(&mut self, face: Face, text: &str, room: f32, scale: f32) -> Vec<String> {
        let space = self.measure(face, " ", scale);
        let (mut lines, mut line, mut width) = (Vec::new(), String::new(), 0.0);
        for word in text.split_whitespace() {
            let size = self.measure(face, word, scale);
            if !line.is_empty() && width + space + size > room {
                lines.push(std::mem::take(&mut line));
                width = 0.0;
            }
            if !line.is_empty() {
                line.push(' ');
                width += space;
            }
            line.push_str(word);
            width += size;
        }
        if !line.is_empty() {
            lines.push(line);
        }

        lines
    }

    /// Рисует подсказку под словом, левый нижний угол которого - `at`, а если снизу не хватает
    /// места - над ним: замечание `error` (текст и ошибка ли это), код на утопленной подложке
    /// во всю ширину карточки, текст описания. Кнопок в подсказке нет.
    pub fn info(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        at: (f64, f64),
        rows: &[InfoRow],
        error: Option<(&str, bool)>,
    ) {
        let theme = self.theme;
        let (pad_y, pad_x) = (PAD.0 * scale, PAD.1 * scale);
        let icon = 24.0 * scale;
        // Ширина по самой длинной строке, но не шире 580 и области.
        let mut widest = error.map_or(0.0, |(text, _)| {
            self.measure(Face::Body, text, scale) + icon
        });
        for row in rows {
            let face = if row.code { Face::Mono } else { Face::Body };
            widest = widest.max(self.measure(face, row.text, scale));
        }
        let most = (WIDTH * scale).min(canvas.area.width as f32 - 8.0 * scale);
        let width = (widest + 2.0 * pad_x).clamp((NARROW * scale).min(most), most.max(1.0));
        let room = width - 2.0 * pad_x;
        let mut parts: Vec<Part> = Vec::new();
        if let Some((text, _)) = error {
            parts.push(Part::Diag(self.wrap_measured(
                Face::Body,
                text,
                room - icon,
                scale,
            )));
        }
        for row in rows {
            match (row.code, parts.last_mut()) {
                (true, Some(Part::Code(code))) => code.push(row),
                (true, _) => parts.push(Part::Code(vec![row])),
                (false, Some(Part::Doc(doc))) => {
                    let wrapped = self.wrap_measured(Face::Body, row.text, room, scale);
                    doc.extend(if wrapped.is_empty() {
                        vec![String::new()]
                    } else {
                        wrapped
                    });
                }
                (false, _) if row.text.trim().is_empty() => {}
                (false, _) => {
                    let wrapped = self.wrap_measured(Face::Body, row.text, room, scale);
                    parts.push(Part::Doc(wrapped));
                }
            }
        }
        // Пустые строки в конце описания не нужны; всё вместе - не больше `LINES` строк.
        let mut left_lines = LINES;
        for part in &mut parts {
            let lines = match part {
                Part::Diag(lines) | Part::Doc(lines) => {
                    while lines.last().is_some_and(String::is_empty) {
                        lines.pop();
                    }
                    lines.truncate(left_lines);
                    lines.len()
                }
                Part::Code(code) => {
                    code.truncate(left_lines);
                    code.len()
                }
            };
            left_lines -= lines;
        }
        parts.retain(|part| match part {
            Part::Diag(lines) | Part::Doc(lines) => !lines.is_empty(),
            Part::Code(code) => !code.is_empty(),
        });
        let (diag, mono, body) = (
            size(DIAG_LINE, scale),
            Face::Mono.line(scale),
            Face::Body.line(scale),
        );
        let tall = |part: &Part| -> usize {
            let pad = 2 * pad_y as usize;
            match part {
                Part::Diag(lines) => pad + lines.len() * diag + size(1.0, scale),
                Part::Code(code) => pad + code.len() * mono,
                Part::Doc(lines) => pad + lines.len() * body + size(4.0, scale),
            }
        };
        let height = parts.iter().map(tall).sum::<usize>();
        if height == 0 {
            return;
        }
        let left = (at.0 as f32).min(canvas.area.width as f32 - width).max(0.0);
        let away = (AWAY * scale) as i32;
        let below = at.1 as i32 + away;
        let line = super::line_height(scale) as i32;
        let top = match below + height as i32 <= canvas.area.height as i32 {
            true => below,
            false => (at.1 as i32 - line - height as i32 - away).max(0),
        };
        let rect = Rect {
            left,
            top,
            width,
            height,
        };
        self.float(canvas, scale, rect, Lift::Low);
        let mut y = top;
        let x = left + pad_x;
        let count = parts.len();
        for (place, part) in parts.iter().enumerate() {
            let part_top = y;
            let part_height = tall(part);
            match part {
                Part::Diag(lines) => {
                    let (sign, color) = match error {
                        Some((_, false)) => (icons::WARNING, theme.warning),
                        _ => (icons::ERROR, theme.error),
                    };
                    let row_top = part_top + pad_y as i32;
                    let sign_top = Face::Icon.centered(row_top, diag, scale);
                    self.sign(canvas, scale, sign, x, sign_top, color);
                    for (index, text) in lines.iter().enumerate() {
                        let row = row_top + (index * diag) as i32;
                        let top = Face::Body.centered(row, diag, scale);
                        self.write(canvas, scale, Face::Body, text, (x + icon, top), theme.text);
                    }
                    // Черта под замечанием отделяет его от кода и описания ниже.
                    if place + 1 < count {
                        let ring = size(1.0, scale);
                        let rule = part_top + (part_height - ring) as i32;
                        canvas.fill(left, rect.right(), rule, ring, self.raised_hair());
                    }
                }
                Part::Code(code) => {
                    // Код - во всю ширину карточки (`pc-hovercard-code`), у края карточки
                    // скруглён по ней.
                    let radius = Lift::Low.radius() * scale;
                    let edges = (left, rect.right());
                    canvas.round(edges, part_top, part_height, radius, theme.inset);
                    let corner = (radius.ceil() as usize).min(part_height / 2);
                    if place > 0 {
                        canvas.fill(edges.0, edges.1, part_top, corner, theme.inset);
                    }
                    if place + 1 < count {
                        let bottom = part_top + (part_height - corner) as i32;
                        canvas.fill(edges.0, edges.1, bottom, corner, theme.inset);
                    }
                    let mut clip =
                        canvas.part(0, 0, (rect.right() - pad_x).max(0.0) as usize, usize::MAX);
                    for (index, row) in code.iter().enumerate() {
                        let top = part_top + pad_y as i32 + (index * mono) as i32;
                        let tint = Some((row.colors, 0, &theme));
                        let laid = super::labels::label(
                            &mut self.labels,
                            &mut self.fonts,
                            Face::Mono,
                            row.text,
                            scale,
                        );
                        let (fonts, glyphs) = (&mut self.fonts, &mut self.glyphs);
                        draw_tinted(&mut clip, fonts, glyphs, laid, (x, top), theme.text, tint);
                    }
                }
                Part::Doc(lines) => {
                    for (index, text) in lines.iter().enumerate() {
                        let top = part_top + pad_y as i32 + (index * body) as i32;
                        self.write(canvas, scale, Face::Body, text, (x, top), theme.muted);
                    }
                }
            }
            y += part_height as i32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_reaches_the_card_edges_without_a_frame() {
        let mut painter = Painter::new();
        let (width, height) = (700, 200);
        let mut pixels = vec![0; width * height];
        let mut canvas = crate::paint::tests::whole(&mut pixels, width);
        let rows = [InfoRow {
            text: "protected const int TIMEOUT = 15;",
            colors: &[],
            code: true,
        }];
        painter.info(&mut canvas, 1.0, (40.0, 30.0), &rows, None);
        // Карточка с верхом 34: код 8 + 18 + 8 во всю её высоту, без полос `raised`.
        let inset = painter.theme.inset;
        let at = |x: usize, y: usize| pixels[y * width + x];
        assert_eq!(at(100, 34), inset);
        assert_eq!(at(100, 34 + 33), inset);
        assert_eq!(at(41 + 10, 34 + 17), inset);
        assert_ne!(at(100, 34 + 34), inset);
    }

    #[test]
    fn text_wraps_by_measured_words() {
        let mut painter = Painter::new();
        let word = painter.measure(Face::Body, "слово", 1.0);
        let space = painter.measure(Face::Body, " ", 1.0);
        let room = 2.0 * word + space + 1.0;
        let text = "слово слово слово";
        assert_eq!(
            painter.wrap_measured(Face::Body, text, room, 1.0),
            ["слово слово", "слово"]
        );
        // Слово шире строки остаётся целым.
        assert_eq!(
            painter.wrap_measured(Face::Body, "слово", 5.0, 1.0),
            ["слово"]
        );
        assert!(
            painter
                .wrap_measured(Face::Body, "  ", 50.0, 1.0)
                .is_empty()
        );
    }
}
