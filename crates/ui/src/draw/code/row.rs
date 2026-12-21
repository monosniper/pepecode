//! Раскладка строки текста: токены, фон выделения и найденного, подчёркивания, фон свёрнутой
//! строки.

use pepe_core::Editor;

use crate::{draw::code::NOTE_GAP, text::Phrase};

/// Подпись о скрытых строках свёрнутой строки, если строка `index` свёрнута.
/// Поле фона свёрнутой строки вокруг её текста и подписи о скрытых строках.
pub const FOLD_BADGE_PAD: f32 = 4.0;

/// Правый край фона свёрнутой строки, текст которой кончается в `end`, с подписью `more`
/// через ячейку `cell` после него.
pub fn fold_badge_right(end: f32, cell: f32, more: &str, scale: f32) -> f32 {
    end + cell * (1 + more.chars().count()) as f32 + FOLD_BADGE_PAD * scale
}

/// Левый край подписи строки, текст которой кончается в `end`: после фона свёрнутой строки с
/// подписью `folded`, если строка свёрнута.
pub fn note_left(end: f32, cell: f32, folded: Option<&str>, scale: f32) -> f32 {
    let end = folded.map_or(end, |more| fold_badge_right(end, cell, more, scale));

    end + NOTE_GAP * cell
}

pub fn folded_lines_label(editor: &Editor, index: usize) -> Option<String> {
    let at = (editor.folds())
        .binary_search_by_key(&index, |fold| fold.head)
        .ok()?;
    let hidden = editor.folds()[at].last - index;

    Some(Phrase::FoldedLines(hidden).to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn note_of_a_folded_line_stands_after_its_plate() {
        let (end, cell) = (100.0, 8.0);
        let plate = super::fold_badge_right(end, cell, "… 28 строк", 1.0);
        assert!(super::note_left(end, cell, Some("… 28 строк"), 1.0) > plate);
        assert_eq!(
            super::note_left(end, cell, None, 1.0),
            end + crate::draw::code::NOTE_GAP * cell
        );
    }
}
