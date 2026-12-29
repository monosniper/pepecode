//! Поле ввода в несколько рядов: перенос по словам, место курсора и выделение по рядам.

use std::ops::Range;

use super::{FieldState, InputView, Painter, field::FieldBorder};
use crate::draw::{Face, PixelRect, Rect, code::CARET_WIDTH, fonts::Line};

/// Поля текста внутри рамки при масштабе 1.
const PAD_SIDE: f32 = 12.0;
const PAD_TOP: f32 = 6.0;
const FACE: Face = Face::Body;

/// Раскладка поля на ряды; ряд - номера символов без перевода строки.
pub struct TextBoxLayout {
    pub rect: Rect,
    pub rows: Vec<Range<usize>>,
    row_height: usize,
    text_left: f32,
    text_top: i32,
}

impl TextBoxLayout {
    pub fn new(painter: &Painter, rect: Rect, text: &str) -> Self {
        let width = (rect.width - painter.scaled(2.0 * PAD_SIDE)).max(1.0);

        TextBoxLayout {
            rect,
            rows: rows(painter, text, width),
            row_height: painter.style.scale.line(FACE),
            text_left: rect.left + painter.scaled(PAD_SIDE),
            text_top: rect.top + painter.style.scale.size(PAD_TOP) as i32,
        }
    }

    /// Сколько рядов видно сразу.
    pub fn page(&self) -> usize {
        let top = (self.text_top - self.rect.top) as usize;

        (self.rect.height.saturating_sub(2 * top) / self.row_height.max(1)).max(1)
    }

    /// Ряд, в котором стоит курсор перед символом `caret`. На стыке рядов одной строки это начало
    /// следующего.
    pub fn row_of(&self, caret: usize) -> usize {
        let row = self.rows.iter().rposition(|row| row.start <= caret);

        row.unwrap_or(0)
    }

    /// Символ, перед которым встанет курсор от нажатия в точке `at`, когда первый видимый ряд -
    /// `first_row`.
    pub fn char_at(
        &self,
        painter: &Painter,
        (x, y): (f64, f64),
        first_row: usize,
        text: &str,
    ) -> usize {
        let row = ((y - f64::from(self.text_top)) / self.row_height as f64).floor();
        let row = (row + first_row as f64).clamp(0.0, (self.rows.len() - 1) as f64) as usize;

        self.char_in_row(painter, row, x as f32 - self.text_left, text)
    }

    /// Символ ряда `row`, край которого ближе всего к месту `x` от начала ряда.
    pub fn char_in_row(&self, painter: &Painter, row: usize, x: f32, text: &str) -> usize {
        let range = self.rows[row].clone();
        let line = painter
            .fonts
            .lay(FACE, &chars(text, range.clone()), painter.style.scale);

        (range.start + line.caret_at(x)).min(self.last_caret(row))
    }

    /// Последнее место курсора в ряду `row`. За последним символом перенесённого ряда начинается
    /// уже следующий ряд.
    pub fn last_caret(&self, row: usize) -> usize {
        let range = &self.rows[row];
        let is_wrapped = (self.rows.get(row + 1)).is_some_and(|next| next.start == range.end);

        range.end - usize::from(is_wrapped)
    }

    /// Место курсора от начала его ряда.
    pub fn caret_x(&self, painter: &Painter, caret: usize, text: &str) -> f32 {
        let start = self.rows[self.row_of(caret)].start;

        painter.width(FACE, &chars(text, start..caret))
    }

    /// Рисует поле; `placeholder` виден, пока оно пустое.
    pub fn paint(
        &self,
        painter: &mut Painter,
        input: InputView,
        (first_row, placeholder): (usize, &str),
        state: FieldState,
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let frame = FieldBorder {
            radius: 6.0,
            surface_color: theme.chrome,
        };
        painter.field_frame(self.rect, frame, state);
        let rect = self.rect;
        let clip = PixelRect {
            left: self.text_left as usize,
            top: self.text_top.max(0) as usize,
            width: (rect.right() - self.text_left - painter.scaled(PAD_SIDE)).max(0.0) as usize + 2,
            height: self.page() * self.row_height,
        };
        let fonts = painter.fonts;
        painter.out.viewport(clip, |out| {
            if input.text.is_empty() {
                let line = fonts.lay(FACE, placeholder, scale);
                out.text(&line, (0.0, 0), theme.dim);
            }
            let caret = input.caret.or(input.preedit.map(|(start, _)| start));
            let caret_row = caret.map(|caret| self.row_of(caret));
            for (row, range) in self.rows.iter().enumerate().skip(first_row) {
                let top = ((row - first_row) * self.row_height) as i32;
                if top >= clip.height as i32 {
                    break;
                }
                let line = fonts.lay(FACE, &chars(input.text, range.clone()), scale);
                let in_row = |(start, end): (usize, usize)| {
                    let (start, end) = (start.max(range.start), end.min(range.end));

                    (start < end).then(|| (start - range.start, end - range.start))
                };
                if let Some((start, end)) = input.selection.and_then(in_row) {
                    for edges in line.char_ranges(start, end) {
                        out.fill(edges, top, self.row_height, theme.selection);
                    }
                }
                out.text(&line, (0.0, top), theme.text);
                if let Some((start, end)) = input.preedit.and_then(in_row) {
                    let thickness = scale.size(1.0);
                    let bottom = top + (self.row_height - thickness) as i32;
                    for edges in line.char_ranges(start, end) {
                        out.fill(edges, bottom, thickness, theme.text);
                    }
                }
                if let Some(caret) = caret.filter(|_| state.focus && caret_row == Some(row)) {
                    let left = char_left(&line, caret - range.start);
                    let thickness = (CARET_WIDTH * scale.ui).round().max(1.0);
                    let edges = (left, left + thickness);
                    out.mark_text_caret(edges, top, self.row_height);
                    if input.caret.is_some() {
                        out.fill(edges, top, self.row_height, theme.cursor);
                    }
                }
            }
        });
    }
}

/// Левый край символа `index` ряда; за последним символом - конец ряда.
fn char_left(line: &Line, index: usize) -> f32 {
    let stops = line.stops();

    stops[index.min(stops.len() - 1)]
}

fn chars(text: &str, range: Range<usize>) -> String {
    text.chars().skip(range.start).take(range.len()).collect()
}

/// Делит текст на ряды не шире `max_width`: по переводам строк, по словам, а слово длиннее ряда -
/// по символам.
fn rows(painter: &Painter, text: &str, max_width: f32) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        let mut row_start = start;
        let mut row_text = String::new();
        let mut index = start;
        for word in line.split_inclusive(' ') {
            let word_len = word.chars().count();
            let joined_text = format!("{row_text}{word}");
            if painter.width(FACE, joined_text.trim_end()) <= max_width {
                (row_text, index) = (joined_text, index + word_len);
                continue;
            }
            if !row_text.is_empty() {
                rows.push(row_start..index);
                (row_start, row_text) = (index, String::new());
            }
            for char in word.chars() {
                row_text.push(char);
                if painter.width(FACE, row_text.trim_end()) > max_width && index > row_start {
                    rows.push(row_start..index);
                    (row_start, row_text) = (index, char.into());
                }
                index += 1;
            }
        }
        rows.push(row_start..index);
        start = index + 1;
    }

    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts};

    fn with_layout<R>(
        text: &str,
        width: f32,
        callback: impl FnOnce(&Painter, TextBoxLayout) -> R,
    ) -> R {
        let fonts = Fonts::new();
        let painter = Painter {
            out: &mut DrawList::default(),
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let rect = Rect {
            left: 0.0,
            top: 0,
            width,
            height: 64,
        };
        let layout = TextBoxLayout::new(&painter, rect, text);

        callback(&painter, layout)
    }

    /// Щелчок правее перенесённого ряда оставляет курсор в этом ряду.
    #[test]
    fn point_after_a_wrapped_row_stays_in_it() {
        let text = "слово за словом\nконец";
        with_layout(text, 90.0, |painter, layout| {
            let row_at = |row| layout.row_of(layout.char_in_row(painter, row, 1000.0, text));
            assert_eq!([row_at(0), row_at(1), row_at(2)], [0, 1, 2]);
            assert_eq!(layout.char_in_row(painter, 1, 1000.0, text), 15);
        });
    }

    #[test]
    fn text_is_wrapped_by_words_and_long_words_by_characters() {
        let row_texts = |text: &str, width: f32| {
            with_layout(text, width, |_, layout| {
                let rows = layout.rows.iter().map(|row| chars(text, row.clone()));
                rows.collect::<Vec<_>>()
            })
        };
        assert_eq!(row_texts("", 200.0), [""]);
        assert_eq!(row_texts("раз\n\nдва\n", 200.0), ["раз", "", "два", ""]);
        assert_eq!(row_texts("слово за словом", 90.0), ["слово за ", "словом"]);
        let long = row_texts(&"ш".repeat(40), 100.0);
        assert!(
            long.len() > 2 && long.concat() == "ш".repeat(40),
            "{long:?}"
        );
    }

    #[test]
    fn caret_is_found_by_the_point_and_back() {
        let text = "слово за словом\nконец";
        with_layout(text, 90.0, |painter, layout| {
            for caret in [0, 3, 9, 12, 15, 16, 21] {
                let row = layout.row_of(caret);
                let x = layout.caret_x(painter, caret, text);
                assert_eq!(layout.char_in_row(painter, row, x, text), caret);
                let point = (
                    f64::from(layout.text_left + x),
                    f64::from(layout.text_top) + (row * layout.row_height) as f64 + 2.0,
                );
                assert_eq!(layout.char_at(painter, point, 0, text), caret);
            }
            assert_eq!(layout.row_of(16), 2, "начало строки после перевода");
        });
    }
}
