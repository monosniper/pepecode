//! Выделение в документе: место под точкой, ссылка, слово и абзац, текст между двумя местами.

use super::{BlockDecoration, Document, Line, TextRun};
use crate::{
    draw::{
        Face,
        parts::{Painter, field::char_edge, markdown::CODE_PAD},
    },
    markdown::BlockKind,
};

impl Line {
    pub(super) fn texts(&self) -> impl Iterator<Item = &TextRun> {
        self.pieces.iter().filter(|piece| !piece.is_list_marker)
    }

    pub(super) fn chars(&self) -> usize {
        self.texts().map(|piece| piece.text.chars().count()).sum()
    }

    pub(super) fn position(&self, offset: usize) -> MarkdownPosition {
        MarkdownPosition {
            block: self.block,
            offset: self.start + offset,
        }
    }

    /// Лежит ли строка между местами `from` и `to`: пустая - если внутри, иначе - если
    /// задета.
    pub(super) fn is_between(&self, (from, to): (MarkdownPosition, MarkdownPosition)) -> bool {
        let (start, end) = (self.position(0), self.position(self.chars()));

        start < to && (end > from || (start == end && start >= from))
    }

    /// Выделенные символы строки между упорядоченными `from` и `to`; пустое - `None`.
    pub(super) fn part(
        &self,
        (from, to): (MarkdownPosition, MarkdownPosition),
    ) -> Option<(usize, usize)> {
        let size = self.chars();
        let here = |spot: MarkdownPosition| match spot.block.cmp(&self.block) {
            std::cmp::Ordering::Less => 0,
            std::cmp::Ordering::Greater => size,
            std::cmp::Ordering::Equal => spot.offset.saturating_sub(self.start).min(size),
        };
        let (start, end) = (here(from), here(to));

        (start < end).then_some((start, end))
    }

    /// Символы `start..end` текста строки; ячейки таблицы - через табуляцию.
    pub(super) fn text(&self, (start, end): (usize, usize)) -> String {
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

/// Что под точкой документа.
#[derive(Clone, Debug, PartialEq)]
pub enum DocumentSpot {
    /// Ссылка или картинка со ссылкой и её адрес.
    Link(String),
    /// Текст строки.
    Text,
    Nothing,
}

impl Document {
    /// Сдвиг документа в области высотой `view` при доле прокрутки текста `share`.
    pub fn shift(&self, view: usize, share: f32) -> f32 {
        share.clamp(0.0, 1.0) * (self.height - view as f32).max(0.0)
    }

    /// Место текста под точкой `(x, y)` от угла области со сдвигом `shift`: ближайшая граница
    /// символов ближайшей по высоте строки. Документ пуст - `None`.
    pub fn position_at(
        &self,
        (x, y): (f32, f32),
        shift: f32,
        painter: &Painter,
    ) -> Option<MarkdownPosition> {
        let scale = painter.style.scale.ui;
        let y = y + shift;
        let below = |line: &Line| line.top + line.height <= y;
        let index = (self.lines.partition_point(below)).min(self.lines.len().checked_sub(1)?);
        let line = &self.lines[index];
        let mut count = 0;
        for piece in line.pieces.iter().filter(|piece| !piece.is_list_marker) {
            let laid = painter
                .fonts
                .lay(piece.face, &piece.text, painter.style.scale);
            let pad = match piece.face == Face::ProseCode {
                true => CODE_PAD * scale,
                false => 0.0,
            };
            let left = line.left + piece.x + pad;
            let size = piece.text.chars().count();
            if x < left + laid.width() {
                let nearest = (0..=size)
                    .min_by(|a, b| {
                        let off = |at| (left + char_edge(laid.stops(), at) - x).abs();
                        off(*a).total_cmp(&off(*b))
                    })
                    .unwrap_or_default();
                return Some(line.position(count + nearest));
            }
            count += size;
        }

        Some(line.position(count))
    }

    /// Ссылка или текст под точкой `(x, y)` от угла области со сдвигом `shift`; ссылки -
    /// поверх текста.
    pub fn hit_at(&self, (x, y): (f32, f32), shift: f32, painter: &Painter) -> DocumentSpot {
        let scale = painter.style.scale.ui;
        let at = |top: f32| (top - shift).round();
        let within = |left: f32, width: f32, top: f32, tall: f32| {
            let top = at(top);
            left <= x && x < left + width && top <= y && y < top + tall.round()
        };
        let mut text = false;
        for line in &self.lines {
            let mut edges = None::<(f32, f32)>;
            for piece in &line.pieces {
                let laid = painter
                    .fonts
                    .lay(piece.face, &piece.text, painter.style.scale);
                let mut left = line.left + piece.x;
                if piece.face == Face::ProseCode {
                    left += CODE_PAD * scale;
                }
                if let Some(url) = &piece.url
                    && within(left, laid.width(), line.top, line.height)
                {
                    return DocumentSpot::Link(url.clone());
                }
                if !piece.is_list_marker {
                    let (from, to) = edges.unwrap_or((left, left));
                    edges = Some((from.min(left), to.max(left + laid.width())));
                }
            }
            if let Some((from, to)) = edges {
                text |= within(from, to - from, line.top, line.height);
            }
        }
        for &(plate, left, right, top, tall) in &self.plates {
            let (BlockDecoration::Picture(block) | BlockDecoration::ImagePlaceholder(block)) =
                plate
            else {
                continue;
            };
            let BlockKind::Image(image) = &self.blocks[block].kind else {
                continue;
            };
            let remote = (image.raster.is_none() && image.remote()).then(|| image.src.clone());
            if let Some(url) = image.link.clone().or(remote)
                && within(left, right - left, top, tall)
            {
                return DocumentSpot::Link(url);
            }
        }
        match text {
            true => DocumentSpot::Text,
            false => DocumentSpot::Nothing,
        }
    }

    /// Слово под местом `spot` (буквы, цифры и `_`); не буква - один символ.
    pub fn word(&self, spot: MarkdownPosition) -> (MarkdownPosition, MarkdownPosition) {
        let text: Vec<char> = (self.lines.iter())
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
        let place = |offset| MarkdownPosition {
            block: spot.block,
            offset,
        };

        (place(start), place(end))
    }

    /// Абзац под местом `spot`: строки его блока между жёсткими переносами (у кода - строка).
    pub fn paragraph(&self, spot: MarkdownPosition) -> (MarkdownPosition, MarkdownPosition) {
        let lines: Vec<&Line> = (self.lines.iter())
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
        let end = lines[last].position(lines[last].chars());

        (lines[first].position(0), end)
    }

    /// Видимый текст между местами `a` и `b` в любом порядке.
    pub fn text(&self, a: MarkdownPosition, b: MarkdownPosition) -> String {
        let chosen = (a.min(b), a.max(b));
        let mut text = String::new();
        let mut started = false;
        for line in (self.lines.iter()).filter(|line| line.is_between(chosen)) {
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

/// Место в тексте предпросмотра: блок и символ в его тексте (маркеры пунктов в текст не входят).
/// Не зависит от ширины и прокрутки: переживает новую раскладку.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct MarkdownPosition {
    pub block: usize,
    pub offset: usize,
}
