//! Колонки, отступы и подписи строки кода - общие с `paint`.

pub use crate::draw::base::{
    CURSOR_WIDTH, FILL_ACTIVE, FILL_HOVER, FILL_SELECTED, NOTE_MIN,
    editor::text::{
        folded_span,
        gutter::{FOLD, GIT, MARK, NUMBER_PAD, TEXT_PAD, digits, gutter_width},
        inlay::{INLAY_MARGIN, INLAY_PAD, cells_before, seek_line, within},
        row::{PLATE_PAD, fold_badge_right, folded_more, note_left},
        sign_start,
    },
};
