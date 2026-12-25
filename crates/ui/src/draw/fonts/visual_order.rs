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
    let placed_graphemes = place(text, tab_width, direction);
    let bytes: Vec<usize> = text.char_indices().map(|(byte, _)| byte).collect();
    for glyph in glyphs {
        // Лигатура занимает места всех своих букв.
        let column = |byte: usize| bytes.partition_point(|&start| start < byte);
        let (start, end) = (column(glyph.start), column(glyph.end));
        let first = placed_graphemes.partition_point(|grapheme| grapheme.next <= start);
        let covered =
            (placed_graphemes[first..].iter()).take_while(|it| it.column < end.max(start + 1));
        let left = covered.map(|grapheme| grapheme.left).min();
        if let (Some(left), Some(grapheme)) = (left, placed_graphemes.get(first)) {
            glyph.x += (left as f32 - grapheme.cell as f32) * cell;
        }
    }
    let (mut boxes, mut caret_edges) = (Vec::new(), Vec::new());
    for grapheme in &placed_graphemes {
        let edge = |cells: usize| cells as f32 * cell;
        let count = grapheme.next - grapheme.column;
        let char_box = (edge(grapheme.left), edge(grapheme.left + grapheme.width));
        boxes.extend(std::iter::repeat_n(char_box, count));
        caret_edges.extend(std::iter::repeat_n(edge(grapheme.caret()), count));
    }
    caret_edges.push(end_cell(&placed_graphemes, direction) as f32 * cell);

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{Face, Fonts, Scale};

    /// Символ, у которого шейпинг не оставил глифа, стоит у курсора после предыдущего.
    #[test]
    fn letter_without_a_glyph_stands_after_the_previous_one() {
        let fonts = Fonts::new();
        let order = |text: &str, lost_glyph: usize, direction| {
            let line = fonts.lay(Face::Body, text, Scale::DEFAULT);
            let mut glyphs = line.layout.glyphs.clone();
            glyphs.sort_by_key(|glyph| glyph.start);
            let edges: Vec<(f32, f32)> = (glyphs.iter())
                .map(|glyph| (glyph.x, glyph.x + glyph.w))
                .collect();
            glyphs.remove(lost_glyph);
            let (order, carets) = order_of_glyphs(text, &glyphs, line.width(), direction);

            (edges, order.boxes, carets, line.width())
        };
        let (edges, boxes, carets, width) = order("אבג", 1, Direction::RightToLeft);
        assert_eq!(boxes[1], (edges[0].0, edges[0].0));
        assert_eq!(carets, [edges[0].1, edges[0].0, edges[2].1, 0.0]);
        let (_, boxes, ..) = order("אבג", 0, Direction::RightToLeft);
        assert_eq!(boxes[0], (width, width));
        let (edges, boxes, carets, width) = order("abc", 1, Direction::LeftToRight);
        assert_eq!(boxes[1], (edges[0].1, edges[0].1));
        assert_eq!(carets, [edges[0].0, edges[0].1, edges[2].0, width]);
        let (_, boxes, ..) = order("abc", 0, Direction::LeftToRight);
        assert_eq!(boxes[0], (0.0, 0.0));
    }
}
