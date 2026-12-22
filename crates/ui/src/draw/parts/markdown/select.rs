//! Выделение в документе: какое место или ссылка под точкой, где границы слова и абзаца, какой
//! текст между двумя местами.

use super::{BlockDecoration, Document, Line, TextRun};
use crate::{
    draw::{
        Face,
        parts::{Painter, field::char_edge, markdown::CODE_PAD},
    },
    markdown::BlockKind,
};

impl Line {
    pub(super) fn text_runs(&self) -> impl Iterator<Item = &TextRun> {
        self.runs.iter().filter(|run| !run.is_list_marker)
    }

    pub(super) fn char_count(&self) -> usize {
        self.text_runs().map(|run| run.text.chars().count()).sum()
    }

    pub(super) fn position(&self, offset: usize) -> MarkdownPosition {
        MarkdownPosition {
            block: self.block,
            offset: self.start + offset,
        }
    }

    /// Лежит ли строка между местами `from` и `to`. Пустая строка должна быть внутри целиком, для
    /// остальных достаточно, чтобы выделение их задевало.
    pub(super) fn is_between(&self, (from, to): (MarkdownPosition, MarkdownPosition)) -> bool {
        let (start, end) = (self.position(0), self.position(self.char_count()));

        start < to && (end > from || (start == end && start >= from))
    }

    /// Какие символы строки выделены между `from` и `to` (`from` не позже `to`); `None` - ни
    /// одного.
    pub(super) fn selected_chars(
        &self,
        (from, to): (MarkdownPosition, MarkdownPosition),
    ) -> Option<(usize, usize)> {
        let char_count = self.char_count();
        let offset_in_line = |position: MarkdownPosition| match position.block.cmp(&self.block) {
            std::cmp::Ordering::Less => 0,
            std::cmp::Ordering::Greater => char_count,
            std::cmp::Ordering::Equal => position.offset.saturating_sub(self.start).min(char_count),
        };
        let (start, end) = (offset_in_line(from), offset_in_line(to));

        (start < end).then_some((start, end))
    }

    /// Символы строки от `start` до `end`. Перед каждой ячейкой таблицы, кроме первой, ставится
    /// табуляция.
    pub(super) fn text(&self, (start, end): (usize, usize)) -> String {
        let mut text = String::new();
        let mut run_start = 0;
        for run in self.text_runs() {
            if run.cell && start < run_start && run_start < end {
                text.push('\t');
            }
            let run_len = run.text.chars().count();
            let (from, to) = (start.max(run_start), end.min(run_start + run_len));
            if from < to {
                text.extend(run.text.chars().skip(from - run_start).take(to - from));
            }
            run_start += run_len;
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
    /// На сколько прокручен документ в области высотой `area_height`, если текст прокручен на долю
    /// `share`.
    pub fn shift(&self, area_height: usize, share: f32) -> f32 {
        share.clamp(0.0, 1.0) * (self.height - area_height as f32).max(0.0)
    }

    /// Место текста под точкой `(x, y)` от угла области при прокрутке `scroll_top`: ближайшая
    /// граница символов в ближайшей по высоте строке. `None`, если документ пуст.
    pub fn position_at(
        &self,
        (x, y): (f32, f32),
        scroll_top: f32,
        painter: &Painter,
    ) -> Option<MarkdownPosition> {
        let scale = painter.style.scale.ui;
        let y = y + scroll_top;
        let is_above = |line: &Line| line.top + line.height <= y;
        let index = (self.lines.partition_point(is_above)).min(self.lines.len().checked_sub(1)?);
        let line = &self.lines[index];
        // У сдвинутого вбок блока точка за его краем указывает на ближний видимый символ.
        let x = match self.wide_block_of(line.block) {
            Some(wide_block) => wide_block.content_x(x),
            None => x,
        };
        let mut run_start = 0;
        for run in line.runs.iter().filter(|run| !run.is_list_marker) {
            let laid_run = painter.fonts.lay(run.face, &run.text, painter.style.scale);
            let padding = match run.face == Face::ProseCode {
                true => CODE_PAD * scale,
                false => 0.0,
            };
            let left = line.left + run.x + padding;
            let run_len = run.text.chars().count();
            if x < left + laid_run.width() {
                let nearest = (0..=run_len)
                    .min_by(|a, b| {
                        let distance =
                            |index| (left + char_edge(laid_run.stops(), index) - x).abs();
                        distance(*a).total_cmp(&distance(*b))
                    })
                    .unwrap_or_default();
                return Some(line.position(run_start + nearest));
            }
            run_start += run_len;
        }

        Some(line.position(run_start))
    }

    /// Ссылка или текст под точкой `(x, y)` от угла области при прокрутке `scroll_top`. Ссылка
    /// важнее текста.
    pub fn hit_at(&self, (x, y): (f32, f32), scroll_top: f32, painter: &Painter) -> DocumentSpot {
        let scale = painter.style.scale.ui;
        let y_at = |top: f32| (top - scroll_top).round();
        let contains = |x: f32, left: f32, width: f32, top: f32, height: f32| {
            let top = y_at(top);
            left <= x && x < left + width && top <= y && y < top + height.round()
        };
        let mut has_text = false;
        for line in &self.lines {
            let line_x = match self.wide_block_of(line.block) {
                Some(wide_block) if !wide_block.shows_x(x) => continue,
                Some(wide_block) => wide_block.content_x(x),
                None => x,
            };
            let contains_point = |left, width| contains(line_x, left, width, line.top, line.height);
            let mut edges = None::<(f32, f32)>;
            for run in &line.runs {
                let laid_run = painter.fonts.lay(run.face, &run.text, painter.style.scale);
                let mut left = line.left + run.x;
                if run.face == Face::ProseCode {
                    left += CODE_PAD * scale;
                }
                if let Some(url) = &run.url
                    && contains_point(left, laid_run.width())
                {
                    return DocumentSpot::Link(url.clone());
                }
                if !run.is_list_marker {
                    let (start, end) = edges.unwrap_or((left, left));
                    edges = Some((start.min(left), end.max(left + laid_run.width())));
                }
            }
            if let Some((start, end)) = edges {
                has_text |= contains_point(start, end - start);
            }
        }
        for &(decoration, left, right, top, height) in &self.decorations {
            let (BlockDecoration::Picture(block) | BlockDecoration::ImagePlaceholder(block)) =
                decoration
            else {
                continue;
            };
            let BlockKind::Image(image) = &self.blocks[block].kind else {
                continue;
            };
            let remote_url =
                (image.raster.is_none() && image.is_remote()).then(|| image.src.clone());
            if let Some(url) = image.link.clone().or(remote_url)
                && contains(x, left, right - left, top, height)
            {
                return DocumentSpot::Link(url);
            }
        }
        match has_text {
            true => DocumentSpot::Text,
            false => DocumentSpot::Nothing,
        }
    }

    /// Слово (буквы, цифры и `_`), внутри которого стоит `position`. Если там не буква, то один
    /// этот символ.
    pub fn word(&self, position: MarkdownPosition) -> (MarkdownPosition, MarkdownPosition) {
        let text: Vec<char> = (self.lines.iter())
            .filter(|line| line.block == position.block)
            .flat_map(Line::text_runs)
            .flat_map(|run| run.text.chars())
            .collect();
        let index = position.offset.min(text.len().saturating_sub(1));
        let is_word = |ch: &char| ch.is_alphanumeric() || *ch == '_';
        let (mut start, mut end) = (index, (index + 1).min(text.len()));
        if text.get(index).is_some_and(is_word) {
            while start > 0 && is_word(&text[start - 1]) {
                start -= 1;
            }
            while end < text.len() && is_word(&text[end]) {
                end += 1;
            }
        }
        let position_at = |offset| MarkdownPosition {
            block: position.block,
            offset,
        };

        (position_at(start), position_at(end))
    }

    /// Абзац, в котором стоит `position`: строки блока между жёсткими переносами, а у кода - одна
    /// строка.
    pub fn paragraph(&self, position: MarkdownPosition) -> (MarkdownPosition, MarkdownPosition) {
        let lines: Vec<&Line> = (self.lines.iter())
            .filter(|line| line.block == position.block)
            .collect();
        let Some(current) = lines.iter().rposition(|line| line.start <= position.offset) else {
            return (position, position);
        };
        let first = (0..=current)
            .rev()
            .find(|&index| index == 0 || !lines[index].separator.is_empty())
            .unwrap_or_default();
        let last = (current + 1..lines.len())
            .find(|&index| !lines[index].separator.is_empty())
            .map_or(lines.len() - 1, |next| next - 1);
        let end = lines[last].position(lines[last].char_count());

        (lines[first].position(0), end)
    }

    /// Видимый текст между местами `a` и `b`, заданными в любом порядке.
    pub fn text(&self, a: MarkdownPosition, b: MarkdownPosition) -> String {
        let selection = (a.min(b), a.max(b));
        let mut text = String::new();
        let mut has_text = false;
        for line in (self.lines.iter()).filter(|line| line.is_between(selection)) {
            if has_text {
                text.push_str(line.separator);
            }
            has_text = true;
            if let Some(chars) = line.selected_chars(selection) {
                text.push_str(&line.text(chars));
            }
        }

        text
    }
}

/// Место в тексте предпросмотра: блок и символ в его тексте (маркеры пунктов в текст не входят). От
/// ширины и прокрутки не зависит, поэтому остаётся верным после новой раскладки.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct MarkdownPosition {
    pub block: usize,
    pub offset: usize,
}
