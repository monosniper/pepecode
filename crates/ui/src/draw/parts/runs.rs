//! Подпись из кусков разными начертаниями: перенос по ширине и рисование.

use super::Painter;
use crate::draw::Face;

/// Кусок подписи одним начертанием.
pub type Run<'a> = (Face, &'a str);

/// Ряд подписи: куски и сколько каждый занимает от её левого края.
struct RunRow {
    pieces: Vec<(f32, Face, String)>,
    width: f32,
}

/// Подпись, разложенная по ширине.
pub(crate) struct RunRows(Vec<RunRow>);

impl RunRows {
    /// Раскладывает `runs` в ряды не шире `max_width`. Слово шире ряда рвётся по буквам.
    pub fn new(painter: &Painter, runs: &[Run], max_width: f32) -> Self {
        let mut rows = vec![RunRow {
            pieces: Vec::new(),
            width: 0.0,
        }];
        for &(face, text) in runs {
            for word in text.split_inclusive([' ', '-', '/']) {
                let mut rest = word;
                while !rest.is_empty() {
                    let row_width = rows.last().map_or(0.0, |row| row.width);
                    let room = max_width - row_width;
                    let is_fitting =
                        |text: &str, room| painter.width(face, text.trim_end()) <= room;
                    let taken = match () {
                        () if is_fitting(rest, room) => rest.len(),
                        () if row_width > 0.0 => 0,
                        () => {
                            let ends = rest
                                .char_indices()
                                .map(|(start, char)| start + char.len_utf8());
                            let fitting = ends.take_while(|&end| is_fitting(&rest[..end], room));
                            let first = rest.chars().next().map_or(1, char::len_utf8);

                            fitting.last().unwrap_or(first)
                        }
                    };
                    if taken == 0 {
                        rows.push(RunRow {
                            pieces: Vec::new(),
                            width: 0.0,
                        });
                        continue;
                    }
                    if let Some(row) = rows.last_mut() {
                        row.push(painter, face, &rest[..taken]);
                    }
                    rest = &rest[taken..];
                }
            }
        }

        RunRows(rows)
    }

    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// Рисует ряды высотой `row_height` от точки `at`; `centered_in` - ширина места, посередине
    /// которого стоит каждый ряд. Цвет кусков `Face::Mono` и `Face::Small` - второй.
    pub fn paint(
        &self,
        painter: &mut Painter,
        (left, top): (f32, i32),
        (row_height, centered_in): (usize, Option<f32>),
        (color, code_color): (u32, u32),
    ) {
        for (index, row) in self.0.iter().enumerate() {
            let row_top = top + (index * row_height) as i32;
            let shift = centered_in.map_or(0.0, |width| ((width - row.width) / 2.0).max(0.0));
            for (piece_left, face, text) in &row.pieces {
                let color = match face {
                    Face::Mono | Face::Small => code_color,
                    _ => color,
                };
                let text_top = painter.style.scale.centered(*face, row_top, row_height);
                painter.write(*face, text, (left + shift + piece_left, text_top), color);
            }
        }
    }
}

impl RunRow {
    fn push(&mut self, painter: &Painter, face: Face, text: &str) {
        match self.pieces.last_mut() {
            Some((left, last_face, last_text)) if *last_face == face => {
                last_text.push_str(text);
                self.width = *left + painter.width(face, last_text);
            }
            _ => {
                self.pieces.push((self.width, face, text.to_owned()));
                self.width += painter.width(face, text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts};

    #[test]
    fn rows_keep_the_whole_text_within_the_width() {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());
        let painter = Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let runs = [
            (Face::Body, "Подмодуль "),
            (Face::Mono, "frontend/оченьдлинноеимябезпробелов/builder"),
        ];
        for width in [20.0, 60.0, 140.0, 1000.0] {
            let rows = RunRows::new(&painter, &runs, width);
            let text: String = (rows.0.iter().flat_map(|row| &row.pieces))
                .map(|(.., text)| text.as_str())
                .collect();
            assert_eq!(text, format!("{}{}", runs[0].1, runs[1].1), "{width}");
            let last = |row: &RunRow| {
                let (left, face, text) = row.pieces.last().unwrap();

                left + painter.width(*face, text.trim_end())
            };
            assert!(rows.0.iter().all(|row| last(row) <= width), "{width}");
        }
        assert_eq!(RunRows::new(&painter, &runs, 1000.0).count(), 1);
    }
}
