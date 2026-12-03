//! Экран настроек: разделы слева, строки выбранного раздела справа.

use super::{Area, Canvas, Painter, chrome::label, draw, line_height, text_height};

/// Чем управляет строка экрана.
pub enum Control {
    /// Ничем: строка только сообщает.
    Info,
    /// Значение текстом: меняется стрелками или вводом.
    Value(String),
    /// Переключатель и пояснение его состояния.
    Toggle(bool, String),
    /// Карточки и номер выбранной.
    Swatches(Vec<Card>, usize),
}

/// Карточка темы или стиля подсветки: имя, фон, цвет имени и образец - слова со своими цветами.
pub type Card = (String, u32, u32, Vec<(&'static str, u32)>);

/// Строка экрана настроек.
pub struct Field {
    pub label: String,
    pub control: Control,
}

/// Что на экране настроек стоит под точкой.
#[derive(Debug, PartialEq)]
pub enum Spot {
    Section(usize),
    /// Строка раздела и номер карточки в ней, если точка на карточке.
    Row(usize, Option<usize>),
}

/// Раскладка экрана в ширинах символа и строках.
const SECTIONS_LEFT: f32 = 3.0;
const SECTIONS_WIDTH: f32 = 22.0;
const ROWS_LEFT: f32 = 26.0;
const VALUE_LEFT: f32 = 52.0;
const SWATCH: f32 = 13.0;
const TITLE: usize = 1;
const TOP: usize = 3;
/// Высота строки с карточками тем, в строках.
const TALL: usize = 4;

/// Строка экрана, с которой начинается каждая строка раздела.
fn tops(rows: &[Field]) -> impl Iterator<Item = usize> + '_ {
    rows.iter().scan(TOP, |top, row| {
        let at = *top;
        *top += if matches!(row.control, Control::Swatches(..)) {
            TALL
        } else {
            1
        };

        Some(at)
    })
}

impl Painter {
    /// Что стоит под точкой `point` экрана настроек с `sections` разделами и строками `rows`.
    pub fn form_spot(
        &mut self,
        point: (f64, f64),
        scale: f32,
        sections: usize,
        rows: &[Field],
        area: Area,
    ) -> Option<Spot> {
        let (cell, line) = (f64::from(self.cell_width(scale)), line_height(scale) as f64);
        let (column, at) = (point.0 / cell, (point.1 / line) as usize);
        // Строка статуса и всё ниже неё - не экран.
        if at >= text_height(area.height, scale) / line_height(scale) {
            return None;
        }
        if column < f64::from(SECTIONS_LEFT + SECTIONS_WIDTH) {
            return at
                .checked_sub(TOP)
                .filter(|&section| section < sections)
                .map(Spot::Section);
        }
        let (index, top) = tops(rows)
            .enumerate()
            .take_while(|&(_, top)| top <= at)
            .last()?;
        match &rows[index].control {
            Control::Swatches(themes, _) if at < top + TALL - 1 => {
                let card = ((column - f64::from(ROWS_LEFT)) / f64::from(SWATCH + 1.0)) as usize;

                Some(Spot::Row(
                    index,
                    Some(card)
                        .filter(|&card| column >= f64::from(ROWS_LEFT) && card < themes.len()),
                ))
            }
            Control::Swatches(..) => None,
            _ => (at == top).then_some(Spot::Row(index, None)),
        }
    }

    /// Рисует экран настроек на месте редактора: разделы `sections` (выбран `section`) и строки
    /// выбранного раздела `rows` (выбрана `picked`).
    pub fn form(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        sections: &[&str],
        section: usize,
        rows: &[Field],
        picked: usize,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let (line, cell) = (line_height(scale), self.cell_width(scale));
        let bottom = text_height(height, scale);
        let fits = |row: usize| (row + 1) * line <= bottom;
        let aside = (SECTIONS_LEFT + SECTIONS_WIDTH) * cell;
        canvas.fill(0.0, aside, 0, bottom, theme.chrome);
        let write = |painter: &mut Self,
                     canvas: &mut Canvas,
                     text: &str,
                     column: f32,
                     row: usize,
                     color: u32| {
            if fits(row) {
                let laid = label(&mut painter.labels, &mut painter.fonts, text, scale);
                draw(
                    canvas,
                    &mut painter.fonts,
                    &mut painter.glyphs,
                    laid,
                    column * cell,
                    (row * line) as i32,
                    color,
                );
            }
        };
        write(self, canvas, "Настройки", SECTIONS_LEFT, TITLE, theme.dim);
        for (index, name) in sections.iter().enumerate() {
            let row = TOP + index;
            if index == section && fits(row) {
                canvas.fill(0.0, aside, (row * line) as i32, line, theme.shown);
                canvas.fill(0.0, 2.0 * scale, (row * line) as i32, line, theme.cursor);
            }
            write(
                self,
                canvas,
                name,
                SECTIONS_LEFT,
                row,
                if index == section {
                    theme.text
                } else {
                    theme.dim
                },
            );
        }
        write(
            self,
            canvas,
            sections.get(section).copied().unwrap_or_default(),
            ROWS_LEFT,
            TITLE,
            theme.text,
        );
        for ((index, row), top) in rows.iter().enumerate().zip(tops(rows)) {
            let y = (top * line) as i32;
            let chosen = index == picked;
            if chosen && fits(top) && !matches!(row.control, Control::Swatches(..) | Control::Info)
            {
                canvas.fill(aside + cell, width as f32, y, line, theme.selection);
            }
            match &row.control {
                Control::Info => write(self, canvas, &row.label, ROWS_LEFT, top, theme.dim),
                Control::Value(value) => {
                    write(self, canvas, &row.label, ROWS_LEFT, top, theme.text);
                    write(self, canvas, value, VALUE_LEFT, top, theme.dim);
                }
                Control::Toggle(on, state) => {
                    write(self, canvas, &row.label, ROWS_LEFT, top, theme.text);
                    if fits(top) {
                        // Переключатель: дорожка-пилюля и круглый ползунок, сдвинутый вправо
                        // у включённого.
                        let (wide, tall, gap) =
                            (34.0 * scale, (18.0 * scale) as usize, 3.0 * scale);
                        let left = VALUE_LEFT * cell;
                        let above = y + (line.saturating_sub(tall) / 2) as i32;
                        let track = if *on { theme.cursor } else { theme.shown };
                        canvas.round((left, left + wide), above, tall, tall as f32 / 2.0, track);
                        let knob = tall as f32 - 2.0 * gap;
                        let from = if *on {
                            left + wide - gap - knob
                        } else {
                            left + gap
                        };
                        let dot = if *on { theme.background } else { theme.dim };
                        canvas.round(
                            (from, from + knob),
                            above + gap as i32,
                            knob as usize,
                            knob / 2.0,
                            dot,
                        );
                    }
                    write(self, canvas, state, VALUE_LEFT + 5.0, top, theme.dim);
                }
                Control::Swatches(themes, selected) => {
                    if !fits(top + TALL - 2) {
                        continue;
                    }
                    for (card, (name, background, text, sample)) in themes.iter().enumerate() {
                        let left = (ROWS_LEFT + card as f32 * (SWATCH + 1.0)) * cell;
                        let (right, tall) = (left + SWATCH * cell, (TALL - 1) * line);
                        // Рамка: яркая у выбранной темы, а у строки под клавишами - у той же карточки.
                        let frame = if card == *selected {
                            theme.cursor
                        } else {
                            theme.shown
                        };
                        let edge = 2.0 * scale;
                        let corner = 6.0 * scale;
                        canvas.round(
                            (left - edge, right + edge),
                            y - edge as i32,
                            tall + 2 * edge as usize,
                            corner + edge,
                            frame,
                        );
                        canvas.round((left, right), y, tall, corner, *background);
                        let mut at = left + cell;
                        for (word, color) in sample {
                            let laid = label(&mut self.labels, &mut self.fonts, *word, scale);
                            let width = laid.width;
                            draw(
                                canvas,
                                &mut self.fonts,
                                &mut self.glyphs,
                                laid,
                                at,
                                y,
                                *color,
                            );
                            at += width;
                        }
                        let laid = label(&mut self.labels, &mut self.fonts, name.as_str(), scale);
                        draw(
                            canvas,
                            &mut self.fonts,
                            &mut self.glyphs,
                            laid,
                            left + cell,
                            y + line as i32,
                            *text,
                        );
                    }
                    if chosen {
                        let below = (top + TALL - 1) * line;
                        canvas.fill(
                            ROWS_LEFT * cell,
                            width as f32,
                            below as i32 - (3.0 * scale) as i32,
                            scale as usize,
                            theme.selection,
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_after_the_theme_cards_start_lower() {
        let row = |control| Field {
            label: String::new(),
            control,
        };
        let rows = [
            row(Control::Swatches(Vec::new(), 0)),
            row(Control::Info),
            row(Control::Value(String::new())),
        ];

        assert_eq!(
            tops(&rows).collect::<Vec<_>>(),
            [TOP, TOP + TALL, TOP + TALL + 1]
        );
    }
}
