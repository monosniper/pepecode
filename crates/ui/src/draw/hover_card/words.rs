//! Слова карточки: какие стоят в коде и описании, какое под указателем и как его подчеркнуть.

use std::ops::Range;

use pepe_core::is_word;

use super::{CardPart, CodeRow, HoverCard, PADDING, RunStyle, text_layout::TextRun};
use crate::draw::{Face, Fonts, Rect, Scale, UiStyle, parts::Painter};

/// Откуда слово карточки; `bytes` - его место в тексте.
#[derive(Clone, Debug, PartialEq)]
pub enum WordSource<'a> {
    /// Код: номер строки подсказки, из которой он взят.
    Code { row: usize, bytes: Range<usize> },
    /// Описание: `is_code` - кусок кода в строке.
    Doc {
        text: &'a str,
        bytes: Range<usize>,
        is_code: bool,
    },
    /// Ссылка описания: её текст и адрес.
    Link { text: &'a str, url: &'a str },
}

/// Слово карточки и где оно стоит: номер строки и кусок описания в ней.
#[derive(Clone, Debug, PartialEq)]
pub struct CardWord<'a> {
    pub source: WordSource<'a>,
    line: usize,
    run: usize,
}

/// Строка карточки: верх от верха карточки, высота и содержимое.
struct CardLine<'a> {
    top: i32,
    height: usize,
    content: LineContent<'a>,
}

enum LineContent<'a> {
    Code(&'a CodeRow),
    Doc(&'a [TextRun]),
}

/// Места слов в тексте. Число и продолжение числа - не слово.
fn words_in(text: &str) -> impl Iterator<Item = Range<usize>> {
    let mut end = 0;
    let words = text.split(|char| !is_word(char)).map(move |word| {
        let start = end + text[end..].find(word).unwrap_or(0);
        end = start + word.len();

        start..end
    });

    words.filter(|bytes| text[bytes.clone()].starts_with(|char: char| !char.is_ascii_digit()))
}

impl HoverCard {
    fn lines(&self, scale: Scale) -> Vec<CardLine<'_>> {
        let padding = (PADDING.0 * scale.ui) as i32;
        let mut part_top = 0;
        let mut lines = Vec::new();
        for part in &self.parts {
            let (_, height) = part.sizes(scale);
            let contents: Vec<LineContent> = match part {
                CardPart::Diag(..) => Vec::new(),
                CardPart::Code(code) => code.iter().map(LineContent::Code).collect(),
                CardPart::Doc(doc) => doc.iter().map(|runs| LineContent::Doc(runs)).collect(),
            };
            for (index, content) in contents.into_iter().enumerate() {
                lines.push(CardLine {
                    top: part_top + padding + (index * height) as i32,
                    height,
                    content,
                });
            }
            part_top += part.height(scale) as i32;
        }

        lines
    }

    /// Видимые слова и ссылки карточки по порядку. Слово, которое перенос разрезал, стоит в списке
    /// по разу на каждую свою часть.
    pub fn words(&self, scale: Scale) -> Vec<CardWord<'_>> {
        let lines = self.lines(scale);

        (lines.iter().enumerate())
            .flat_map(|(index, line)| line.words(index))
            .collect()
    }

    /// Номер слова под точкой `at` карточки, которая стоит на месте `rect`.
    pub fn word_at(
        &self,
        at: (f32, i32),
        rect: Rect,
        style: &UiStyle,
        fonts: &Fonts,
    ) -> Option<usize> {
        let scale = style.scale;
        let lines = self.lines(scale);
        let line_index = lines.iter().position(|line| {
            let top = rect.top + line.top;

            (top..top + line.height as i32).contains(&at.1)
        })?;
        let words_above: usize = (lines[..line_index].iter())
            .map(|line| line.words(line_index).len())
            .sum();
        let text_left = rect.left + PADDING.1 * scale.ui;
        let word_index = (lines[line_index].words(line_index).iter()).position(|word| {
            let edges = lines[line_index].edges(word, scale, fonts);

            edges.is_some_and(|(left, right)| (text_left + left..text_left + right).contains(&at.0))
        })?;

        Some(words_above + word_index)
    }

    /// Подчёркивает слово с номером `word`, а разрезанное переносом - во всех строках, где оно есть.
    pub(super) fn underline(&self, word: usize, painter: &mut Painter, rect: Rect) {
        let (style, fonts) = (painter.style, painter.fonts);
        let scale = style.scale;
        let words = self.words(scale);
        let Some(underlined) = words.get(word) else {
            return;
        };
        let lines = self.lines(scale);
        let text_left = rect.left + PADDING.1 * scale.ui;
        let is_same_word = |word: &&CardWord| match word.source {
            WordSource::Code { .. } => word.source == underlined.source,
            _ => *word == underlined,
        };
        for word in words.iter().filter(is_same_word) {
            let line = &lines[word.line];
            let Some((left, right)) = line.edges(word, scale, fonts) else {
                continue;
            };
            let thickness = scale.size(1.0);
            let top = rect.top + line.top + line.height as i32 - 2 * thickness as i32;
            let color = line.color(word, style);
            let edges = (text_left + left, text_left + right);
            painter.out.fill(edges, top, thickness, color);
        }
    }
}

impl<'a> CardLine<'a> {
    /// Слова строки с номером `index`.
    fn words(&self, index: usize) -> Vec<CardWord<'a>> {
        match self.content {
            LineContent::Code(code) => {
                let shown = code.shown_bytes();
                let is_shown =
                    |bytes: &Range<usize>| bytes.start < shown.end && shown.start < bytes.end;
                let words = words_in(&code.source.text).filter(is_shown);

                words
                    .map(|bytes| CardWord {
                        source: WordSource::Code {
                            row: code.source.row,
                            bytes,
                        },
                        line: index,
                        run: 0,
                    })
                    .collect()
            }
            LineContent::Doc(runs) => (runs.iter().enumerate())
                .flat_map(|(run_index, run)| {
                    let word = |source| CardWord {
                        source,
                        line: index,
                        run: run_index,
                    };
                    let text = run.text.trim_end();

                    match &run.style {
                        RunStyle::Link(url) => vec![word(WordSource::Link { text, url })],
                        style => words_in(text)
                            .map(|bytes| {
                                word(WordSource::Doc {
                                    text,
                                    bytes,
                                    is_code: *style == RunStyle::Code,
                                })
                            })
                            .collect(),
                    }
                })
                .collect(),
        }
    }

    /// Края слова `word` этой строки от левого края текста карточки.
    fn edges(&self, word: &CardWord, scale: Scale, fonts: &Fonts) -> Option<(f32, f32)> {
        let (face, left, text, bytes) = match (&self.content, &word.source) {
            (LineContent::Code(code), WordSource::Code { bytes, .. }) => {
                let shown = code.shown_bytes();
                let start = bytes.start.max(shown.start) - shown.start;
                let end = bytes.end.min(shown.end) - shown.start;

                (Face::Mono, code.line.left, &*code.line.text, start..end)
            }
            (LineContent::Doc(runs), source) => {
                let run = runs.get(word.run)?;
                let bytes = match source {
                    WordSource::Doc { bytes, .. } => bytes.clone(),
                    _ => 0..run.text.trim_end().len(),
                };

                (run.face, run.x, &*run.text, bytes)
            }
            _ => return None,
        };
        let right = |end: usize| left + fonts.width(face, &text[..end], scale);

        Some((right(bytes.start), right(bytes.end)))
    }

    /// Цвет, которым написано слово `word`.
    fn color(&self, word: &CardWord, style: &UiStyle) -> u32 {
        let theme = &style.theme;
        match (&self.content, &word.source) {
            (LineContent::Code(code), WordSource::Code { bytes, .. }) => {
                let colors = code.source.colors.iter();
                let mut colors = colors.filter(|(start, end, _)| {
                    (*start as usize..*end as usize).contains(&bytes.start)
                });

                (colors.next()).map_or(theme.text, |(.., kind)| theme.syntax[kind.index()])
            }
            (LineContent::Doc(runs), _) => match runs.get(word.run).map(|run| &run.style) {
                Some(RunStyle::Strong | RunStyle::Code | RunStyle::Block) => theme.text,
                _ => theme.muted,
            },
            _ => theme.text,
        }
    }
}

impl CodeRow {
    /// Какие байты строки кода показаны в этой строке карточки.
    fn shown_bytes(&self) -> Range<usize> {
        self.line.start..self.line.start + self.line.text.len()
    }
}
