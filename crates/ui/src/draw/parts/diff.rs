//! Сравнение двух версий файла: сплошной текст одной колонкой или рядом, изменённые строки и слова
//! подсвечены, а длинные куски без изменений свёрнуты.

use std::{borrow::Cow, ops::Range, sync::Arc};

use pepe_core::{
    Snapshot, bidi,
    cells::advance,
    diff::{LineChange, Lines, word_changes},
};

use super::{GhostButton, Painter};
use crate::{
    draw::{
        Face, Fit, HAIRLINE_ALPHA, Icon, Label, LineColors, PixelRect, Rect, Size, UiStyle,
        code::{NOTE_MIN, note_left, sign_width},
    },
    syntax::FileHighlight,
    text::Phrase,
};

/// Размеры при масштабе 1: колонка номера и её поле, колонка знака, строка свёрнутого и отступ в
/// ней, кнопка отката и её поля, рамка изменения, скругление слова.
const NUMBER: f32 = 44.0;
const NUMBER_PAD: f32 = 8.0;
const SIGN: f32 = 20.0;
const FOLD: f32 = 24.0;
const FOLD_LEFT: f32 = 20.0;
const FOLD_GAP: f32 = 6.0;
const REVERT: f32 = 24.0;
const REVERT_MARGIN: f32 = 4.0;
const REVERT_RIGHT: f32 = 20.0;
const WORD_RADIUS: f32 = 2.0;
/// Сколько строк без изменений видно вокруг изменения; скрытых не бывает меньше `MIN_HIDDEN`.
const CONTEXT: usize = 3;
const MIN_HIDDEN: usize = 4;
/// Столько символов длинной строки видно.
const MAX_LINE_LEN: usize = 10_000;

/// Строка сравнения. Номера строк - с нуля в своей версии, `change` - номер изменения.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffRow {
    Same {
        old: usize,
        new: usize,
    },
    /// Удалённая строка; `pair` - новая, с которой она сравнивается по словам.
    Old {
        line: usize,
        pair: Option<usize>,
        change: usize,
    },
    New {
        line: usize,
        pair: Option<usize>,
        change: usize,
    },
    /// Строки изменения рядом; у короткой стороны строки нет.
    Pair {
        old: Option<usize>,
        new: Option<usize>,
        change: usize,
    },
    /// Свёрнутые строки без изменений, начиная с этих.
    Fold {
        old: usize,
        new: usize,
        count: usize,
    },
}

impl DiffRow {
    pub fn change(&self) -> Option<usize> {
        match *self {
            DiffRow::Old { change, .. }
            | DiffRow::New { change, .. }
            | DiffRow::Pair { change, .. } => Some(change),
            DiffRow::Same { .. } | DiffRow::Fold { .. } => None,
        }
    }
}

/// Строки сравнения текстов из `line_counts` строк. `is_expanded` говорит, развёрнуты ли эти строки
/// прежнего текста, в которых нет изменений.
pub fn diff_rows(
    changes: &[LineChange],
    line_counts: (usize, usize),
    is_split: bool,
    is_expanded: impl Fn(Range<usize>) -> bool,
) -> Vec<DiffRow> {
    let mut rows = Vec::new();
    let (mut old, mut new) = (0, 0);
    let push_same = |rows: &mut Vec<DiffRow>, (old, new): (usize, usize), end: usize| {
        let count = end - old;
        let context_before = if old == 0 { 0 } else { CONTEXT };
        let context_after = if end == line_counts.0 { 0 } else { CONTEXT };
        let same = |range: Range<usize>| {
            range.map(move |offset| DiffRow::Same {
                old: old + offset,
                new: new + offset,
            })
        };
        let hidden_count = count.saturating_sub(context_before + context_after);
        let first_hidden = old + context_before;
        if hidden_count < MIN_HIDDEN || is_expanded(first_hidden..first_hidden + hidden_count) {
            return rows.extend(same(0..count));
        }
        rows.extend(same(0..context_before));
        rows.push(DiffRow::Fold {
            old: first_hidden,
            new: new + context_before,
            count: hidden_count,
        });
        rows.extend(same(context_before + hidden_count..count));
    };
    for (index, change) in changes.iter().enumerate() {
        push_same(&mut rows, (old, new), change.old.start);
        let (old_count, new_count) = (change.old.len(), change.new.len());
        let old_line = |offset| (offset < old_count).then(|| change.old.start + offset);
        let new_line = |offset| (offset < new_count).then(|| change.new.start + offset);
        match is_split {
            true => rows.extend((0..old_count.max(new_count)).map(|offset| DiffRow::Pair {
                old: old_line(offset),
                new: new_line(offset),
                change: index,
            })),
            false => {
                // По словам сравниваются строки, которых поровну: иначе неясно, какая с какой.
                let pairs = old_count == new_count;
                rows.extend((0..old_count).map(|offset| DiffRow::Old {
                    line: change.old.start + offset,
                    pair: new_line(offset).filter(|_| pairs),
                    change: index,
                }));
                rows.extend((0..new_count).map(|offset| DiffRow::New {
                    line: change.new.start + offset,
                    pair: old_line(offset).filter(|_| pairs),
                    change: index,
                }));
            }
        }
        (old, new) = (change.old.end, change.new.end);
    }
    push_same(&mut rows, (old, new), line_counts.0.max(old));

    rows
}

/// Верх и низ каждой строки сравнения от его начала, в пикселях.
pub fn diff_row_edges(style: &UiStyle, rows: &[DiffRow]) -> Vec<(f64, f64)> {
    let (line, fold) = (style.line(), style.scale.size(FOLD));
    let mut top = 0;
    let edges = rows.iter().map(|row| {
        let start = top;
        top += match row {
            DiffRow::Fold { .. } => fold,
            _ => line,
        };

        (start as f64, top as f64)
    });

    edges.collect()
}

/// Одна из версий файла.
#[derive(Clone, Copy)]
pub struct DiffSide<'a> {
    pub text: &'a Snapshot,
    pub colors: Option<&'a FileHighlight>,
}

pub struct DiffView<'a> {
    pub old: DiffSide<'a>,
    pub new: DiffSide<'a>,
    /// Номер в файле первой строки обеих версий: сравнивают и часть файла.
    pub first_line: usize,
    pub rows: &'a [DiffRow],
    pub edges: &'a [(f64, f64)],
    pub is_split: bool,
    /// Прокрутка вниз и вбок, в пикселях.
    pub top: f64,
    pub left: f64,
    pub tab_width: usize,
    /// Надпись кнопки отката; `None` - эти версии не правят.
    pub revert_label: Option<&'a str>,
    pub hovered: Option<DiffSpot>,
    /// Подпись после конца удалённой строки под указателем.
    pub removed_note: Option<&'a str>,
}

impl DiffSpot {
    /// Изменение, к которому относится место.
    fn change(self) -> Option<usize> {
        match self {
            DiffSpot::Change(change)
            | DiffSpot::Removed { change, .. }
            | DiffSpot::Revert(change) => Some(change),
            DiffSpot::Fold(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffSpot {
    /// Изменение с этим номером.
    Change(usize),
    /// Удалённая строка изменения.
    Removed { line: usize, change: usize },
    /// Кнопка отката у изменения.
    Revert(usize),
    /// Свёрнутые строки, начиная с этой строки прежнего текста.
    Fold(usize),
}

/// Вид строки одной версии: цвет фона, знак и цвет изменённых слов.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LineKind {
    Same,
    /// Строка без изменений в колонке прежней версии.
    SameOld,
    Old,
    New,
}

/// Колонки одной версии: левый край и ширина.
#[derive(Clone, Copy)]
struct Column {
    left: f32,
    width: f32,
}

/// Ширина колонки номеров текста из `line_count` строк.
fn number_width(painter: &Painter, line_count: usize) -> f32 {
    let digits = line_count.max(1).ilog10() as f32 + 1.0;
    let digit_width = painter.width(Face::Small, "0");

    painter
        .scaled(NUMBER)
        .max(digits * digit_width + painter.scaled(2.0 * NUMBER_PAD))
}

/// Ширина колонки знаков.
fn sign_column(painter: &Painter) -> f32 {
    let scale = painter.style.scale;

    sign_width(SIGN, scale.ui, painter.fonts.cell(scale))
}

/// Показанная часть строки `line`: на месте скрытого - многоточие.
pub(crate) fn shown_line(line: &str) -> Cow<'_, str> {
    match line.char_indices().nth(MAX_LINE_LEN) {
        Some((end, _)) => format!("{}…", &line[..end]).into(),
        None => line.into(),
    }
}

/// Сколько ячеек занимает показанная часть строки `line`.
pub fn shown_cells(line: &str, tab_width: usize) -> usize {
    advance(&shown_line(line), 0, tab_width)
}

impl DiffView<'_> {
    /// Ширина номеров и знака перед текстом.
    fn text_left(&self, painter: &Painter) -> f32 {
        let line_count =
            self.first_line + self.old.text.line_count().max(self.new.text.line_count());
        let number = number_width(painter, line_count);
        let number_columns = if self.is_split { 1.0 } else { 2.0 };

        number * number_columns + sign_column(painter)
    }

    /// На сколько текст можно прокрутить вбок в области шириной `width`; самая длинная строка
    /// занимает `longest_line` ячеек.
    pub fn max_left(&self, painter: &Painter, width: f32, longest_line: usize) -> f64 {
        let column = if self.is_split { width / 2.0 } else { width };
        let cell = painter.fonts.cell(painter.style.scale);
        let text_width = longest_line as f32 * cell;

        f64::from((self.text_left(painter) + text_width + 2.0 * cell - column).max(0.0))
    }

    /// Видимые строки области высотой `height`: номер и верх.
    pub fn visible(&self, height: usize) -> impl Iterator<Item = (usize, i32)> {
        let first = self.edges.partition_point(|edges| edges.1 <= self.top);
        let bottom = self.top + height as f64;
        let edges = self.edges[first..].iter().enumerate();

        edges
            .take_while(move |(_, edges)| edges.0 < bottom)
            .map(move |(offset, edges)| (first + offset, (edges.0 - self.top).round() as i32))
    }

    /// Место кнопки отката изменения, верх которого в точке `top`, в области шириной `width`. Пока
    /// верх изменения выше области, кнопка держится у её края.
    fn revert_rect(&self, painter: &Painter, label: &str, (width, top): (f32, i32)) -> Rect {
        let button_width = painter.labeled_width(Face::Label, label);
        let margin = painter.style.scale.size(REVERT_MARGIN) as i32;

        Rect {
            left: width - painter.scaled(REVERT_RIGHT) - button_width,
            top: top.max(0) + margin,
            width: button_width,
            height: painter.style.scale.size(REVERT),
        }
    }

    /// Верх и низ изменения `change` относительно области.
    fn change_edges(&self, change: usize) -> Option<(i32, i32)> {
        let first = self
            .rows
            .iter()
            .position(|row| row.change() == Some(change))?;
        let count = (self.rows[first..].iter())
            .take_while(|row| row.change() == Some(change))
            .count();
        let edge = |y: f64| (y - self.top).round() as i32;

        Some((
            edge(self.edges[first].0),
            edge(self.edges[first + count - 1].1),
        ))
    }

    /// Что под точкой `at` области размером `size`.
    pub fn under(
        &self,
        painter: &Painter,
        at: (f64, f64),
        size: (usize, usize),
    ) -> Option<DiffSpot> {
        let rows = self.visible(size.1);
        let (index, _) = rows.take_while(|(_, top)| f64::from(*top) <= at.1).last()?;
        if at.1 + self.top >= self.edges[index].1 {
            return None;
        }
        let row = self.rows[index];
        if let DiffRow::Fold { old, .. } = row {
            return Some(DiffSpot::Fold(old));
        }
        let change = row.change()?;
        let button = self.revert_label.and_then(|label| {
            let (top, _) = self.change_edges(change)?;

            Some(self.revert_rect(painter, label, (size.0 as f32, top)))
        });

        Some(match button.is_some_and(|rect| rect.contains(at)) {
            true => DiffSpot::Revert(change),
            false => match row {
                DiffRow::Old { line, .. } => DiffSpot::Removed { line, change },
                _ => DiffSpot::Change(change),
            },
        })
    }

    /// Рисует видимые строки в области размером `size`.
    pub fn paint(&self, painter: &mut Painter, size: (usize, usize)) {
        let (width, height) = (size.0 as f32, size.1);
        let theme = painter.style.theme;
        painter.out.fill((0.0, width), 0, height, theme.background);
        let area = PixelRect {
            left: 0,
            top: 0,
            width: size.0,
            height,
        };
        painter.viewport(area, |painter| {
            for (index, top) in self.visible(height) {
                self.paint_row(painter, self.rows[index], (width, top));
            }
            if self.is_split {
                let middle = (width / 2.0).round();
                let border = painter.style.scale.size(1.0) as f32;
                let hair = painter.style.on_text(HAIRLINE_ALPHA);
                painter.out.fill((middle, middle + border), 0, height, hair);
            }
            self.paint_hovered_change(painter, (width, height));
        });
    }

    fn paint_row(&self, painter: &mut Painter, row: DiffRow, (width, top): (f32, i32)) {
        let full_column = Column { left: 0.0, width };
        let half = |index: f32| Column {
            left: (width / 2.0).round() * index,
            width: (width / 2.0).round(),
        };
        match row {
            DiffRow::Fold { old, count, .. } => {
                self.paint_fold(painter, (old, count), (width, top))
            }
            DiffRow::Same { old, new } if self.is_split => {
                let numbers = [Some(old), Some(new)];
                self.paint_line(
                    painter,
                    (half(0.0), top),
                    (LineKind::SameOld, None),
                    &numbers[..1],
                );
                self.paint_line(
                    painter,
                    (half(1.0), top),
                    (LineKind::Same, None),
                    &numbers[1..],
                );
            }
            DiffRow::Same { old, new } => {
                let numbers = [Some(old), Some(new)];
                self.paint_line(
                    painter,
                    (full_column, top),
                    (LineKind::Same, None),
                    &numbers,
                );
            }
            DiffRow::Old { line, pair, .. } => {
                let numbers = [Some(line), None];
                self.paint_line(painter, (full_column, top), (LineKind::Old, pair), &numbers);
            }
            DiffRow::New { line, pair, .. } => {
                let numbers = [None, Some(line)];
                self.paint_line(painter, (full_column, top), (LineKind::New, pair), &numbers);
            }
            DiffRow::Pair { old, new, .. } => {
                for (column, line, pair, kind) in [
                    (half(0.0), old, new, LineKind::Old),
                    (half(1.0), new, old, LineKind::New),
                ] {
                    match line {
                        Some(_) => self.paint_line(painter, (column, top), (kind, pair), &[line]),
                        None => {
                            let edges = (column.left, column.left + column.width);
                            let line_height = painter.style.line();
                            let filler_color = painter.style.theme.inset;
                            painter.out.fill(edges, top, line_height, filler_color);
                        }
                    }
                }
            }
        }
    }

    /// Рисует строку вида `kind` с номерами `numbers` в колонке. Текст берётся из версии, чей номер
    /// последний; `pair` - строка другой версии, с которой он сравнивается по словам.
    fn paint_line(
        &self,
        painter: &mut Painter,
        (column, top): (Column, i32),
        (kind, pair): (LineKind, Option<usize>),
        numbers: &[Option<usize>],
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let line_height = painter.style.line();
        let edges = (column.left, column.left + column.width);
        let (fill, sign) = match kind {
            LineKind::Same | LineKind::SameOld => (None, None),
            LineKind::Old => (Some(theme.removed), Some(("−", theme.deleted))),
            LineKind::New => (Some(theme.changed), Some(("+", theme.added))),
        };
        if let Some(fill) = fill {
            painter.out.fill(edges, top, line_height, fill);
        }
        let line_count =
            self.first_line + self.old.text.line_count().max(self.new.text.line_count());
        let number_column = number_width(painter, line_count);
        let mut left = column.left;
        for number in numbers {
            let number_edges = (left, left + number_column - painter.scaled(NUMBER_PAD));
            left += number_column;
            if let Some(number) = number {
                let label = (self.first_line + number + 1).to_string();
                let row = (number_edges, top, line_height);
                painter.row_aside((Face::Small, &label), row, theme.dim);
            }
        }
        if let Some((sign, color)) = sign {
            let edges = (left, left + sign_column(painter));
            painter.write_centered((Face::Code, sign), (edges, top, line_height), color);
        }
        left += sign_column(painter);
        let Some(line) = numbers.iter().rev().flatten().next().copied() else {
            return;
        };
        let (side, other) = match kind {
            LineKind::Old | LineKind::SameOld => (self.old, self.new),
            LineKind::Same | LineKind::New => (self.new, self.old),
        };
        let text = Lines::get(side.text, line);
        let text = shown_line(&text);
        let words = pair.map(|pair| {
            let other_text = Lines::get(other.text, pair);
            // Из равных сопоставлений слов выбор зависит от направления, а у обеих сторон он один.
            match kind {
                LineKind::Old | LineKind::SameOld => word_changes(&text, &other_text).0,
                LineKind::Same | LineKind::New => word_changes(&other_text, &text).1,
            }
        });
        let (added, deleted) = theme.changed_words();
        let word_fill = if kind == LineKind::Old {
            deleted
        } else {
            added
        };
        let clip = PixelRect {
            left: left.round() as usize,
            top: top.max(0) as usize,
            width: (edges.1 - left).max(0.0) as usize,
            height: (line_height as i32 + top.min(0)).max(0) as usize,
        };
        let shift = self.left as f32;
        let layout = (self.tab_width, 0, bidi::line_direction(&text));
        let laid_line = (painter.fonts).lay_code(&text, layout, scale);
        let colors = (side.colors.and_then(|colors| colors.get(line))).map(|spans| LineColors {
            spans: Arc::clone(spans),
            base: 0,
        });
        painter.viewport(clip, |painter| {
            let line_top = top.min(0);
            for word in words.into_iter().flatten() {
                for (from, to) in laid_line.char_ranges(word.start, word.end) {
                    let edges = (from - shift, to - shift);
                    let radius = painter.scaled(WORD_RADIUS);
                    (painter.out).round(edges, (line_top, line_height), radius, word_fill);
                }
            }
            let code = Label::scrolled(&laid_line, (-shift, line_top), (clip.width, clip.height));
            painter.out.code(&code, theme.text, colors);
        });
        let is_hovered =
            matches!(self.hovered, Some(DiffSpot::Removed { line: it, .. }) if it == line);
        if kind == LineKind::Old && is_hovered && !self.is_split {
            // Строка, прокрученная за свой конец, кончается у начала места: слева - номера строк.
            let text_end = (left - shift + laid_line.width()).max(left);
            self.paint_removed_note(painter, (text_end, edges.1), top);
        }
    }

    /// Рисует подпись удалённой строки, текст которой кончается в `text_end`. Подпись не доходит до
    /// места кнопки отката у края `right`.
    fn paint_removed_note(&self, painter: &mut Painter, (text_end, right): (f32, f32), top: i32) {
        let Some(note) = self.removed_note else {
            return;
        };
        let scale = painter.style.scale;
        let cell = painter.fonts.cell(scale);
        let button_width =
            (self.revert_label).map_or(0.0, |label| painter.labeled_width(Face::Label, label));
        let left = note_left(text_end, cell, None, scale.ui);
        let available_width = right - painter.scaled(REVERT_RIGHT) - button_width - cell - left;
        if available_width < NOTE_MIN * cell {
            return;
        }
        let row = ((left, left + available_width), top, painter.style.line());
        let color = painter.style.theme.dim;
        painter.write_row((Face::Caption, note), row, Fit::CutEnd, color);
    }

    fn paint_fold(
        &self,
        painter: &mut Painter,
        (old, count): (usize, usize),
        (width, top): (f32, i32),
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let height = scale.size(FOLD);
        painter.out.fill((0.0, width), top, height, theme.current);
        let color = match self.hovered == Some(DiffSpot::Fold(old)) {
            true => theme.text,
            false => theme.dim,
        };
        let left = painter.scaled(FOLD_LEFT);
        painter.icon(Icon::ChevronDown, Size::S12, (left, top, height), color);
        let label = Phrase::UnchangedLines(count).to_string();
        let left = left + scale.icon(Size::S12) + painter.scaled(FOLD_GAP);
        let row = ((left, width), top, height);
        painter.write_row((Face::Caption, &label), row, Fit::CutEnd, color);
    }

    /// Обводит изменение под указателем рамкой и рисует у него кнопку отката.
    fn paint_hovered_change(&self, painter: &mut Painter, (width, height): (f32, usize)) {
        let change = self.hovered.and_then(DiffSpot::change);
        let Some((label, change)) = self.revert_label.zip(change) else {
            return;
        };
        let Some((top, bottom)) = self.change_edges(change) else {
            return;
        };
        let theme = painter.style.theme;
        let border = painter.style.scale.size(1.0);
        let side = (border as f32, border);
        for edge_top in [top, bottom - border as i32] {
            painter
                .out
                .fill((0.0, width), edge_top, border, theme.control);
        }
        let visible = (top.max(0), bottom.min(height as i32));
        let visible_height = (visible.1 - visible.0).max(0) as usize;
        for edges in [(0.0, side.0), (width - side.0, width)] {
            painter
                .out
                .fill(edges, visible.0, visible_height, theme.control);
        }
        let rect = self.revert_rect(painter, label, (width, top));
        let surface = theme.raised;
        let border = border as f32;
        painter.bordered_rect(
            (rect.left, rect.right()),
            (rect.top, rect.height),
            (painter.scaled(4.0), border),
            (theme.control, surface),
        );
        let ghost = GhostButton {
            rect,
            radius: 4.0,
            surface,
            hovered: self.hovered == Some(DiffSpot::Revert(change)),
            is_on: false,
            disabled: false,
        };
        painter.labeled_button((Icon::Undo, label, Face::Label), ghost, theme.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts, Item};
    use pepe_core::Buffer;

    /// Короткая удалённая строка прокручена за свой конец: подпись не ложится на номера строк.
    #[test]
    fn note_of_a_scrolled_line_stands_after_the_numbers() {
        let fonts = Fonts::new();
        let text = |text: &str| {
            Buffer::decoded(std::path::Path::new("a"), text.as_bytes(), None).snapshot()
        };
        let (old, new) = (text("ab"), text(""));
        let rows = [DiffRow::Old {
            line: 0,
            pair: None,
            change: 0,
        }];
        let edges = diff_row_edges(&DEFAULT_STYLE, &rows);
        let note_left = |left: f64| {
            let mut out = DrawList::default();
            let view = DiffView {
                old: DiffSide {
                    text: &old,
                    colors: None,
                },
                new: DiffSide {
                    text: &new,
                    colors: None,
                },
                first_line: 0,
                rows: &rows,
                edges: &edges,
                is_split: false,
                top: 0.0,
                left,
                tab_width: 4,
                revert_label: None,
                hovered: Some(DiffSpot::Removed { line: 0, change: 0 }),
                removed_note: Some("подпись"),
            };
            let painter = &mut Painter {
                out: &mut out,
                style: &DEFAULT_STYLE,
                fonts: &fonts,
            };
            view.paint(painter, (900, 400));
            let texts = out.texts();

            texts.iter().find(|it| it.text == "подпись").unwrap().left
        };
        let cell = fonts.cell(DEFAULT_STYLE.scale);
        // Строка в две ячейки: дальше её конца подпись уже не сдвигается.
        let line_width = 2.0 * cell;
        assert_eq!(note_left(500.0), note_left(f64::from(line_width)));
        assert!((note_left(0.0) - note_left(500.0) - line_width).abs() < 1.0);
    }

    /// Слова, отмеченные у прежней и у новой строки, - одна и та же замена: переставленное слово
    /// отмечено с обеих сторон.
    #[test]
    fn both_sides_mark_the_same_change_of_words() {
        let fonts = Fonts::new();
        let text = |text: &str| {
            Buffer::decoded(std::path::Path::new("a"), text.as_bytes(), None).snapshot()
        };
        for (old, new) in [
            ("pub async fn load()", "async pub fn load()"),
            ("static const int a;", "const static int a;"),
        ] {
            let (old_text, new_text) = (text(old), text(new));
            let rows = [
                DiffRow::Old {
                    line: 0,
                    pair: Some(0),
                    change: 0,
                },
                DiffRow::New {
                    line: 0,
                    pair: Some(0),
                    change: 0,
                },
            ];
            let edges = diff_row_edges(&DEFAULT_STYLE, &rows);
            let side = |text| DiffSide { text, colors: None };
            let view = DiffView {
                old: side(&old_text),
                new: side(&new_text),
                first_line: 0,
                rows: &rows,
                edges: &edges,
                is_split: false,
                top: 0.0,
                left: 0.0,
                tab_width: 4,
                revert_label: None,
                hovered: None,
                removed_note: None,
            };
            let mut out = DrawList::default();
            let painter = &mut Painter {
                out: &mut out,
                style: &DEFAULT_STYLE,
                fonts: &fonts,
            };
            view.paint(painter, (900, 400));
            let (added, deleted) = DEFAULT_STYLE.theme.changed_words();
            let cell = fonts.cell(DEFAULT_STYLE.scale);
            // Отметки слов в символах строки: место кода отсчитывается от его начала.
            let marked = |color: u32| -> Vec<Range<usize>> {
                let column = |x: f32| (x / cell).round() as usize;

                (out.items().iter())
                    .filter_map(|item| match item {
                        Item::Round {
                            edges, color: it, ..
                        } if *it == color => Some(column(edges.0)..column(edges.1)),
                        _ => None,
                    })
                    .collect()
            };
            let (expected_old, expected_new) = word_changes(old, new);
            assert!(!expected_old.is_empty() && !expected_new.is_empty());
            assert_eq!(marked(deleted), expected_old, "{old}");
            assert_eq!(marked(added), expected_new, "{new}");
        }
    }

    fn change(old: Range<usize>, new: Range<usize>) -> LineChange {
        LineChange { old, new }
    }

    /// Конца длинной строки не видно, и она это показывает.
    #[test]
    fn cut_line_ends_with_an_ellipsis() {
        let line = "ж".repeat(MAX_LINE_LEN);
        assert_eq!(shown_line(&line), line);
        let shown = shown_line(&format!("{line}ж")).into_owned();
        assert_eq!(shown, format!("{line}…"));
        assert_eq!(shown_cells(&format!("{line}жж"), 4), MAX_LINE_LEN + 1);
    }

    #[test]
    fn unchanged_lines_are_folded_around_the_changes() {
        let changes = [change(20..21, 20..22), change(30..31, 31..31)];
        let rows = diff_rows(&changes, (100, 100), false, |_| false);
        let folds: Vec<_> = (rows.iter())
            .filter(|row| matches!(row, DiffRow::Fold { .. }))
            .copied()
            .collect();
        let fold = |old, new, count| DiffRow::Fold { old, new, count };
        // Между изменениями девять строк: скрытых было бы три, и они показаны.
        assert_eq!(folds, [fold(0, 0, 17), fold(34, 34, 66)]);
        assert_eq!(rows.len(), 1 + 3 + 3 + 9 + 1 + 3 + 1);
        let expanded = diff_rows(&changes, (100, 100), false, |old| old.start == 0);
        assert_eq!(expanded.len(), rows.len() - 1 + 17);
    }

    #[test]
    fn changed_lines_stand_one_under_another_or_side_by_side() {
        let changes = [change(0..2, 0..1)];
        let old = |line| DiffRow::Old {
            line,
            pair: None,
            change: 0,
        };
        let new = DiffRow::New {
            line: 0,
            pair: None,
            change: 0,
        };
        let rows = diff_rows(&changes, (2, 1), false, |_| false);
        assert_eq!(rows, [old(0), old(1), new]);
        let pair = |old, new| DiffRow::Pair {
            old,
            new,
            change: 0,
        };
        let rows = diff_rows(&changes, (2, 1), true, |_| false);
        assert_eq!(rows, [pair(Some(0), Some(0)), pair(Some(1), None)]);
    }
}
