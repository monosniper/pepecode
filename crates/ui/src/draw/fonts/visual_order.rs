//! Порядок показа разложенной строки с письмом справа налево: места символов на экране.

use std::sync::Arc;

use cosmic_text::LayoutGlyph;
use pepe_core::bidi::{Direction, LineOrder, PlacedGrapheme, end_cell, place};

/// Места символов строки, которые стоят не в порядке символов.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VisualOrder {
    /// Левый и правый край каждого символа.
    pub(crate) boxes: Arc<Vec<(f32, f32)>>,
    pub(crate) direction: Direction,
}

/// Переставляет глифы `glyphs` моноширинной строки `text`, разложенной в порядке символов по
/// ячейкам шириной `cell`. Возвращает места символов и места курсора перед каждым и в конце.
pub(crate) fn reorder_grid(
    text: &str,
    glyphs: &mut [LayoutGlyph],
    (cell, tab_width): (f32, usize),
    direction: Direction,
) -> (VisualOrder, Arc<Vec<f32>>) {
    let placed_graphemes = place(text, tab_width, direction);
    move_glyphs(glyphs, &placed_graphemes, cell);

    char_places(&placed_graphemes, direction, cell)
}

/// Переставляет глифы, разложенные в порядке символов, на места графем `placed_graphemes`.
pub(crate) fn move_glyphs(
    glyphs: &mut [LayoutGlyph],
    placed_graphemes: &[PlacedGrapheme],
    cell: f32,
) {
    for glyph in glyphs {
        let first =
            placed_graphemes.partition_point(|grapheme| grapheme.byte as usize <= glyph.start);
        let first = first.saturating_sub(1);
        // Лигатура занимает места всех своих букв.
        let end = glyph.end.max(glyph.start + 1);
        let covered = (placed_graphemes[first..].iter()).take_while(|it| (it.byte as usize) < end);
        let left = covered.map(|grapheme| grapheme.left).min();
        if let (Some(left), Some(grapheme)) = (left, placed_graphemes.get(first)) {
            glyph.x += (left as f32 - grapheme.cell as f32) * cell;
        }
    }
}

/// Места символов строки и места курсора перед каждым и в конце.
pub(crate) fn char_places(
    placed_graphemes: &[PlacedGrapheme],
    direction: Direction,
    cell: f32,
) -> (VisualOrder, Arc<Vec<f32>>) {
    let count = placed_graphemes.last().map_or(0, |last| last.next as usize);
    let (mut boxes, mut caret_edges) = (Vec::with_capacity(count), Vec::with_capacity(count + 1));
    let edge = |cells: u32| cells as f32 * cell;
    for grapheme in placed_graphemes {
        let char_box = (edge(grapheme.left), edge(grapheme.left + grapheme.width));
        let caret = edge(grapheme.caret());
        for _ in grapheme.column..grapheme.next {
            boxes.push(char_box);
            caret_edges.push(caret);
        }
    }
    caret_edges.push(end_cell(placed_graphemes, direction) as f32 * cell);
    let boxes = Arc::new(boxes);

    (VisualOrder { boxes, direction }, Arc::new(caret_edges))
}

/// Места всех символов строки `order` в ячейках шириной `cell`. У частей строки, разложенных для
/// разных её мест, они общие.
pub(crate) struct OrderedPlaces {
    pub(crate) order: Arc<LineOrder>,
    pub(crate) cell: f32,
    pub(crate) visual_order: VisualOrder,
    pub(crate) caret_edges: Arc<Vec<f32>>,
}

impl OrderedPlaces {
    pub(crate) fn new(order: &Arc<LineOrder>, cell: f32) -> Self {
        let (visual_order, caret_edges) =
            char_places(&order.placed_graphemes, order.direction, cell);

        OrderedPlaces {
            order: Arc::clone(order),
            cell,
            visual_order,
            caret_edges,
        }
    }
}

/// То же для строки, глифы которой шейпинг уже поставил по местам.
pub(crate) fn order_of_glyphs(
    text: &str,
    glyphs: &[LayoutGlyph],
    width: f32,
    direction: Direction,
) -> (VisualOrder, Arc<Vec<f32>>) {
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
    let boxes = Arc::new(boxes);

    (VisualOrder { boxes, direction }, Arc::new(caret_edges))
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
        assert_eq!(*carets, [edges[0].1, edges[0].0, edges[2].1, 0.0]);
        let (_, boxes, ..) = order("אבג", 0, Direction::RightToLeft);
        assert_eq!(boxes[0], (width, width));
        let (edges, boxes, carets, width) = order("abc", 1, Direction::LeftToRight);
        assert_eq!(boxes[1], (edges[0].1, edges[0].1));
        assert_eq!(*carets, [edges[0].0, edges[0].1, edges[2].0, width]);
        let (_, boxes, ..) = order("abc", 0, Direction::LeftToRight);
        assert_eq!(boxes[0], (0.0, 0.0));
    }
}
