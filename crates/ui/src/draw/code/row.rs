//! Свёрнутая строка: подпись о числе скрытых строк, её фон и место подписи после конца строки.

use pepe_core::Editor;

use crate::{draw::code::NOTE_GAP, text::Phrase};

/// Поле фона свёрнутой строки вокруг её текста и подписи о скрытых строках.
pub const FOLD_BADGE_PAD: f32 = 4.0;

/// Правый край фона свёрнутой строки, текст которой кончается в `end`. Подпись `label` стоит через
/// ячейку `cell` после текста.
pub fn fold_badge_right(end: f32, cell: f32, label: &str, scale: f32) -> f32 {
    end + cell * (1 + label.chars().count()) as f32 + FOLD_BADGE_PAD * scale
}

/// Левый край подписи строки, текст которой кончается в `end`. Если строка свёрнута, подпись стоит
/// после её фона с подписью о скрытых строках `folded`.
pub fn note_left(end: f32, cell: f32, folded: Option<&str>, scale: f32) -> f32 {
    let end = folded.map_or(end, |label| fold_badge_right(end, cell, label, scale));

    end + NOTE_GAP * cell
}

/// Подпись о числе скрытых строк, если строка `index` свёрнута.
pub fn folded_lines_label(editor: &Editor, index: usize) -> Option<String> {
    let fold_index = (editor.folds())
        .binary_search_by_key(&index, |fold| fold.head)
        .ok()?;
    let hidden_count = editor.folds()[fold_index].last - index;

    Some(Phrase::FoldedLines(hidden_count).to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn note_of_a_folded_line_stands_after_its_plate() {
        let (end, cell) = (100.0, 8.0);
        let badge_right = super::fold_badge_right(end, cell, "… 28 строк", 1.0);
        assert!(super::note_left(end, cell, Some("… 28 строк"), 1.0) > badge_right);
        assert_eq!(
            super::note_left(end, cell, None, 1.0),
            end + crate::draw::code::NOTE_GAP * cell
        );
    }
}
