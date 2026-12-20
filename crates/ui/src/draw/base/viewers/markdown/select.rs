//! Выделение в предпросмотре Markdown: место под точкой, слово и абзац под ним, текст между
//! двумя местами.

use super::{CODE_PAD, Line, TextRun, Type, shape_font};
use crate::draw::base::Painter;
use crate::markdown::{Block, Kind};

/// Место в тексте предпросмотра: блок и символ в его тексте (знаки пунктов в текст не входят).
/// Не зависит от ширины и прокрутки: переживает новую раскладку.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct MarkdownSpot {
    pub block: usize,
    pub offset: usize,
}

impl Line {
    fn texts(&self) -> impl Iterator<Item = &TextRun> {
        self.pieces.iter().filter(|piece| !piece.mark)
    }

    fn chars(&self) -> usize {
        self.texts().map(|piece| piece.text.chars().count()).sum()
    }

    fn spot(&self, offset: usize) -> MarkdownSpot {
        MarkdownSpot {
            block: self.block,
            offset: self.start + offset,
        }
    }

    /// Лежит ли строка между местами `from` и `to`: пустая - если внутри, иначе - если
    /// задета.
    fn within(&self, (from, to): (MarkdownSpot, MarkdownSpot)) -> bool {
        let (start, end) = (self.spot(0), self.spot(self.chars()));

        start < to && (end > from || (start == end && start >= from))
    }

    /// Выделенные символы строки между упорядоченными `from` и `to`; пустое - `None`.
    pub(super) fn part(&self, (from, to): (MarkdownSpot, MarkdownSpot)) -> Option<(usize, usize)> {
        let size = self.chars();
        let here = |spot: MarkdownSpot| match spot.block.cmp(&self.block) {
            std::cmp::Ordering::Less => 0,
            std::cmp::Ordering::Greater => size,
            std::cmp::Ordering::Equal => spot.offset.saturating_sub(self.start).min(size),
        };
        let (start, end) = (here(from), here(to));

        (start < end).then_some((start, end))
    }

    /// Символы `start..end` текста строки; ячейки таблицы - через табуляцию.
    fn text(&self, (start, end): (usize, usize)) -> String {
        let mut text = String::new();
        let mut count = 0;
        for piece in self.texts() {
            if piece.cell && start < count && count < end {
                text.push('\t');
            }
            let size = piece.text.chars().count();
            let (from, to) = (start.max(count), end.min(count + size));
            if from < to {
                text.extend(piece.text.chars().skip(from - count).take(to - from));
            }
            count += size;
        }

        text
    }
}

/// Граница символа `index` по границам `stops` разложенного куска; за концом - его конец.
pub(super) fn stop(stops: &[f32], index: usize) -> f32 {
    stops
        .get(index)
        .or(stops.last())
        .copied()
        .unwrap_or_default()
}

/// Начало строк в тексте их блока и что стоит перед первой строкой блока в скопированном
/// тексте: следующий пункт и строка таблицы - с новой строки, прочие блоки - через пустую.
pub(super) fn join(lines: &mut [Line], blocks: &[Block]) {
    let mut chars = 0;
    for index in 0..lines.len() {
        let block = lines[index].block;
        if index == 0 || lines[index - 1].block != block {
            chars = 0;
            let tight = (block.checked_sub(1).and_then(|before| blocks.get(before)))
                .zip(blocks.get(block))
                .is_some_and(|(before, now)| {
                    matches!(
                        (&before.kind, &now.kind),
                        (Kind::Item(..), Kind::Item(..)) | (Kind::Row(_), Kind::Row(_))
                    )
                });
            lines[index].separator = if tight { "\n" } else { "\n\n" };
        }
        lines[index].start = chars;
        chars += lines[index].chars();
    }
}

impl Painter {
    /// Место текста предпросмотра Markdown под точкой окна `point` по последнему кадру:
    /// ближайшая граница символов ближайшей по высоте строки. Документ пуст - `None`.
    pub fn markdown_spot(&mut self, (x, y): (f64, f64)) -> Option<MarkdownSpot> {
        let Self {
            document, fonts, ..
        } = self;
        let scale = f32::from_bits(document.key.as_ref()?.2);
        let x = (x - document.origin.0) as f32;
        let y = (y - document.origin.1) as f32 + document.shift;
        let below = |line: &Line| line.top + line.height <= y;
        let index =
            (document.lines.partition_point(below)).min(document.lines.len().checked_sub(1)?);
        let line = &document.lines[index];
        let shaped = document.shaped.get_mut(index)?.get_or_insert_with(|| {
            (line.pieces.iter())
                .map(|piece| shape_font(fonts, &piece.text, piece.kind.font(scale)))
                .collect()
        });
        let mut count = 0;
        for (piece, laid) in line.pieces.iter().zip(shaped.iter()) {
            if piece.mark {
                continue;
            }
            let pad = if piece.kind == Type::Code {
                CODE_PAD * scale
            } else {
                0.0
            };
            let left = line.left + piece.x + pad;
            let size = piece.text.chars().count();
            if x < left + laid.width {
                let nearest = (0..=size)
                    .min_by(|a, b| {
                        let off = |at| (left + stop(&laid.stops, at) - x).abs();
                        off(*a).total_cmp(&off(*b))
                    })
                    .unwrap_or_default();
                return Some(line.spot(count + nearest));
            }
            count += size;
        }

        Some(line.spot(count))
    }

    /// Слово под местом `spot` (буквы, цифры и `_`); не буква - один символ.
    pub fn markdown_word(&self, spot: MarkdownSpot) -> (MarkdownSpot, MarkdownSpot) {
        let text: Vec<char> = (self.document.lines.iter())
            .filter(|line| line.block == spot.block)
            .flat_map(Line::texts)
            .flat_map(|piece| piece.text.chars())
            .collect();
        let at = spot.offset.min(text.len().saturating_sub(1));
        let word = |sign: &char| sign.is_alphanumeric() || *sign == '_';
        let (mut start, mut end) = (at, (at + 1).min(text.len()));
        if text.get(at).is_some_and(word) {
            while start > 0 && word(&text[start - 1]) {
                start -= 1;
            }
            while end < text.len() && word(&text[end]) {
                end += 1;
            }
        }
        let place = |offset| MarkdownSpot {
            block: spot.block,
            offset,
        };

        (place(start), place(end))
    }

    /// Абзац под местом `spot`: строки его блока между жёсткими переносами (у кода - строка).
    pub fn markdown_paragraph(&self, spot: MarkdownSpot) -> (MarkdownSpot, MarkdownSpot) {
        let lines: Vec<&Line> = (self.document.lines.iter())
            .filter(|line| line.block == spot.block)
            .collect();
        let Some(here) = lines.iter().rposition(|line| line.start <= spot.offset) else {
            return (spot, spot);
        };
        let first = (0..=here)
            .rev()
            .find(|&index| index == 0 || !lines[index].separator.is_empty())
            .unwrap_or_default();
        let last = (here + 1..lines.len())
            .find(|&index| !lines[index].separator.is_empty())
            .map_or(lines.len() - 1, |next| next - 1);
        let end = lines[last].spot(lines[last].chars());

        (lines[first].spot(0), end)
    }

    /// Видимый текст предпросмотра между местами `a` и `b` в любом порядке.
    pub fn markdown_text(&self, a: MarkdownSpot, b: MarkdownSpot) -> String {
        let chosen = (a.min(b), a.max(b));
        let mut text = String::new();
        let mut started = false;
        for line in (self.document.lines.iter()).filter(|line| line.within(chosen)) {
            if started {
                text.push_str(line.separator);
            }
            started = true;
            if let Some(part) = line.part(chosen) {
                text.push_str(&line.text(part));
            }
        }

        text
    }
}
