//! Порядок показа разложенной строки с письмом справа налево: места символов на экране.

use cosmic_text::LayoutGlyph;
use pepe_core::bidi::{Direction, end_cell, place};

/// Места символов строки, которые стоят не в порядке символов.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VisualOrder {
    /// Левый и правый край каждого символа.
    pub(crate) boxes: Vec<(f32, f32)>,
    pub(crate) direction: Direction,
}

/// Переставляет глифы `glyphs` моноширинной строки `text`, разложенной в порядке символов по
/// ячейкам шириной `cell`. Возвращает места символов и места курсора перед каждым и в конце.
pub(crate) fn reorder_grid(
    text: &str,
    glyphs: &mut [LayoutGlyph],
    (cell, tab_width): (f32, usize),
    direction: Direction,
) -> (VisualOrder, Vec<f32>) {
    let placed = place(text, tab_width, direction);
    let bytes: Vec<usize> = text.char_indices().map(|(byte, _)| byte).collect();
    for glyph in glyphs {
        // Лигатура занимает места всех своих букв.
        let column = |byte: usize| bytes.partition_point(|&start| start < byte);
        let (start, end) = (column(glyph.start), column(glyph.end));
        let first = placed.partition_point(|grapheme| grapheme.next <= start);
        let covered = (placed[first..].iter()).take_while(|it| it.column < end.max(start + 1));
        let left = covered.map(|grapheme| grapheme.left).min();
        if let (Some(left), Some(grapheme)) = (left, placed.get(first)) {
            glyph.x += (left as f32 - grapheme.cell as f32) * cell;
        }
    }
    let (mut boxes, mut caret_edges) = (Vec::new(), Vec::new());
    for grapheme in &placed {
        let edge = |cells: usize| cells as f32 * cell;
        let count = grapheme.next - grapheme.column;
        let char_box = (edge(grapheme.left), edge(grapheme.left + grapheme.width));
        boxes.extend(std::iter::repeat_n(char_box, count));
        caret_edges.extend(std::iter::repeat_n(edge(grapheme.caret()), count));
    }
    caret_edges.push(end_cell(&placed, direction) as f32 * cell);

    (VisualOrder { boxes, direction }, caret_edges)
}

/// То же для строки, глифы которой шейпинг уже поставил по местам.
pub(crate) fn order_of_glyphs(
    text: &str,
    glyphs: &[LayoutGlyph],
    width: f32,
    direction: Direction,
) -> (VisualOrder, Vec<f32>) {
    let end = match direction {
        Direction::LeftToRight => width,
        Direction::RightToLeft => 0.0,
    };
    let (mut boxes, mut caret_edges) = (Vec::new(), Vec::new());
    // Символ без своего глифа стоит у курсора после предыдущего.
    let mut next_caret = width - end;
    for (byte, _) in text.char_indices() {
        let cluster = (glyphs.iter()).filter(|glyph| (glyph.start..glyph.end).contains(&byte));
        let (mut left, mut right, mut is_right_to_left) = (f32::INFINITY, f32::NEG_INFINITY, false);
        for glyph in cluster {
            (left, right) = (left.min(glyph.x), right.max(glyph.x + glyph.w));
            is_right_to_left = glyph.level.is_rtl();
        }
        if left > right {
            (left, right) = (next_caret, next_caret);
        }
        let caret = if is_right_to_left { right } else { left };
        next_caret = left + right - caret;
        boxes.push((left, right));
        caret_edges.push(caret);
    }
    caret_edges.push(end);

    (VisualOrder { boxes, direction }, caret_edges)
}
