//! Экран настроек: разделы слева, строки выбранного раздела справа.

use super::{Area, Canvas, Face, Painter, line_height, text_height};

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

/// Карточка темы или стиля подсветки.
#[derive(Clone)]
pub struct Card {
    pub name: String,
    pub background: u32,
    /// Цвет имени.
    pub text: u32,
    /// Образец: слова со своими цветами.
    pub sample: Vec<(&'static str, u32)>,
}

/// Строка экрана настроек.
pub struct Field<A = ()> {
    pub label: String,
    pub control: Control,
    /// Что делает строка: его разбирает экран настроек, отрисовке оно не нужно.
    pub act: A,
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
fn tops<A>(rows: &[Field<A>]) -> impl Iterator<Item = usize> + '_ {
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

/// На сколько строк экрана сдвинуты строки раздела, чтобы выбранная `picked` была видна
/// целиком на экране из `lines` строк.
fn shift<A>(rows: &[Field<A>], picked: usize, lines: usize) -> usize {
    let Some((top, row)) = tops(rows).zip(rows).nth(picked) else {
        return 0;
    };
    let tall = if matches!(row.control, Control::Swatches(..)) {
        TALL
    } else {
        1
    };

    (top + tall).saturating_sub(lines)
}

/// С какой карточки начинается ряд в области шириной `columns` ячеек: выбранная `selected`
/// видна, даже если весь ряд не помещается.
fn first_card(columns: f64, selected: usize) -> usize {
    let room = (columns - f64::from(ROWS_LEFT) + 1.0) / f64::from(SWATCH + 1.0);

    selected.saturating_sub((room.floor() as usize).max(1) - 1)
}

impl Painter {
    /// Что стоит под точкой `point` экрана настроек с `sections` разделами и строками `rows`
    /// (выбрана `picked`).
    pub fn form_spot<A>(
        &mut self,
        point: (f64, f64),
        scale: f32,
        sections: usize,
        (rows, picked): (&[Field<A>], usize),
        area: Area,
    ) -> Option<Spot> {
        let (cell, line) = (f64::from(self.cell_width(scale)), line_height(scale) as f64);
        let (column, at) = (point.0 / cell, (point.1 / line) as usize);
        let lines = text_height(area.height, scale) / line_height(scale);
        // Строка статуса и всё ниже неё - не экран.
        if at >= lines {
            return None;
        }
        if column < f64::from(SECTIONS_LEFT + SECTIONS_WIDTH) {
            return at
                .checked_sub(TOP)
                .filter(|&section| section < sections)
                .map(Spot::Section);
        }
        if at < TOP {
            return None;
        }
        // Строки раздела сдвинуты вместе с выбранной.
        let at = at + shift(rows, picked, lines);
        let (index, top) = tops(rows)
            .enumerate()
            .take_while(|&(_, top)| top <= at)
            .last()?;
        match &rows[index].control {
            Control::Swatches(themes, selected) if at < top + TALL - 1 => {
                let first = first_card(area.width as f64 / cell, *selected);
                let card =
                    first + ((column - f64::from(ROWS_LEFT)) / f64::from(SWATCH + 1.0)) as usize;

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
    pub fn form<A>(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        sections: &[&str],
        section: usize,
        rows: &[Field<A>],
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
                painter.write(
                    canvas,
                    scale,
                    Face::Code,
                    text,
                    (column * cell, (row * line) as i32),
                    color,
                );
            }
        };
        write(self, canvas, "Настройки", SECTIONS_LEFT, TITLE, theme.dim);
        self.sections(canvas, scale, sections, section);
        write(
            self,
            canvas,
            sections.get(section).copied().unwrap_or_default(),
            ROWS_LEFT,
            TITLE,
            theme.text,
        );
        let shift = shift(rows, picked, bottom / line);
        for ((index, row), top) in rows.iter().enumerate().zip(tops(rows)) {
            // Строки, ушедшие сдвигом выше начала раздела, не видны.
            let Some(top) = top.checked_sub(shift).filter(|&top| top >= TOP) else {
                continue;
            };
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
                        self.toggle(canvas, scale, y, *on);
                    }
                    write(self, canvas, state, VALUE_LEFT + 5.0, top, theme.dim);
                }
                Control::Swatches(themes, selected) => {
                    if !fits(top + TALL - 2) {
                        continue;
                    }
                    let first = first_card(f64::from(width as f32 / cell), *selected);
                    let shown = themes.get(first..).unwrap_or_default();
                    self.swatches(canvas, scale, y, shown, selected - first);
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

    /// Список разделов слева: выбранный `section` - на подложке с чертой у края.
    fn sections(&mut self, canvas: &mut Canvas, scale: f32, sections: &[&str], section: usize) {
        let theme = self.theme;
        let (line, cell) = (line_height(scale), self.cell_width(scale));
        let bottom = text_height(canvas.area.height, scale);
        let aside = (SECTIONS_LEFT + SECTIONS_WIDTH) * cell;
        for (index, name) in sections.iter().enumerate() {
            let row = TOP + index;
            if (row + 1) * line > bottom {
                break;
            }
            let y = (row * line) as i32;
            let color = match index == section {
                true => {
                    canvas.fill(0.0, aside, y, line, theme.shown);
                    canvas.fill(0.0, 2.0 * scale, y, line, theme.cursor);
                    theme.text
                }
                false => theme.dim,
            };
            self.write(
                canvas,
                scale,
                Face::Code,
                name,
                (SECTIONS_LEFT * cell, y),
                color,
            );
        }
    }

    /// Переключатель в строке с верхом `y`: дорожка-пилюля и круглый ползунок, сдвинутый
    /// вправо у включённого.
    fn toggle(&mut self, canvas: &mut Canvas, scale: f32, y: i32, on: bool) {
        let theme = self.theme;
        let (line, cell) = (line_height(scale), self.cell_width(scale));
        let (wide, tall, gap) = (34.0 * scale, (18.0 * scale) as usize, 3.0 * scale);
        let left = VALUE_LEFT * cell;
        let above = y + (line.saturating_sub(tall) / 2) as i32;
        let track = if on { theme.cursor } else { theme.shown };
        canvas.round((left, left + wide), above, tall, tall as f32 / 2.0, track);
        let knob = tall as f32 - 2.0 * gap;
        let from = if on {
            left + wide - gap - knob
        } else {
            left + gap
        };
        let dot = if on { theme.background } else { theme.dim };
        let top = above + gap as i32;
        canvas.round((from, from + knob), top, knob as usize, knob / 2.0, dot);
    }

    /// Карточки тем с верхом `y`: фон, образец текста её цветами и имя; рамка яркая у
    /// выбранной `selected`.
    fn swatches(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        y: i32,
        themes: &[Card],
        selected: usize,
    ) {
        let theme = self.theme;
        let (line, cell) = (line_height(scale), self.cell_width(scale));
        for (
            card,
            Card {
                name,
                background,
                text,
                sample,
            },
        ) in themes.iter().enumerate()
        {
            let left = (ROWS_LEFT + card as f32 * (SWATCH + 1.0)) * cell;
            let (right, tall) = (left + SWATCH * cell, (TALL - 1) * line);
            let frame = if card == selected {
                theme.cursor
            } else {
                theme.shown
            };
            let (edge, corner) = (2.0 * scale, 6.0 * scale);
            let outer = (left - edge, right + edge);
            let (top, size) = (y - edge as i32, tall + 2 * edge as usize);
            canvas.round(outer, top, size, corner + edge, frame);
            canvas.round((left, right), y, tall, corner, *background);
            let mut at = left + cell;
            for (word, color) in sample {
                at += self.write(canvas, scale, Face::Code, word, (at, y), *color);
            }
            let below = (left + cell, y + line as i32);
            self.write(canvas, scale, Face::Code, name.as_str(), below, *text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_after_the_theme_cards_start_lower() {
        let row = |control| Field {
            act: (),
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

    #[test]
    fn rows_shift_only_to_show_the_picked_one() {
        let rows: Vec<_> = (0..30)
            .map(|_| Field {
                act: (),
                label: String::new(),
                control: Control::Info,
            })
            .collect();
        let lines = TOP + 10;
        assert_eq!(shift(&rows, 9, lines), 0);
        assert_eq!(shift(&rows, 10, lines), 1);
        assert_eq!(shift(&rows, 29, lines), 20);
    }

    #[test]
    fn picked_card_beyond_the_edge_slides_the_row() {
        let cards = 13;
        let card = Card {
            name: String::new(),
            background: 0,
            text: 0,
            sample: Vec::new(),
        };
        let rows = [Field {
            act: (),
            label: String::new(),
            control: Control::Swatches(vec![card; cards], cards - 1),
        }];
        let mut painter = Painter::new();
        let scale = 1.0;
        let cell = f64::from(painter.cell_width(scale));
        let line = line_height(scale) as f64;
        // Ряд на три карточки: последняя стоит третьей.
        let columns = f64::from(ROWS_LEFT + 3.0 * (SWATCH + 1.0));
        let area = Area {
            left: 0,
            top: 0,
            width: (columns * cell) as usize,
            height: 40 * line_height(scale),
        };
        let column = f64::from(ROWS_LEFT + 2.0 * (SWATCH + 1.0) + 1.0);
        let point = (column * cell, (TOP as f64 + 0.5) * line);
        assert_eq!(
            painter.form_spot(point, scale, 0, (&rows, 0), area),
            Some(Spot::Row(0, Some(cards - 1)))
        );
        assert_eq!(first_card(1000.0, cards - 1), 0);
    }
}
