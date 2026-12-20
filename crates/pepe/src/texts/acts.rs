//! Область открытого текста: его действия и клавиши.

use std::path::PathBuf;

use pepe_lib::viewers::kind::ViewKind;

use super::open::Open;
use crate::{
    exec::{
        Reader, View,
        input::{Context, K},
        view::{Area, AreaKind, AreaView, Keys},
    },
    preview::view::preview_area,
    viewers::view::view_area,
};

/// Действия текста; первое - только при нескольких курсорах.
const ACTS: &[K] = &[
    K::CommonCancel,
    K::FileSave,
    K::CodeFixes,
    K::EditNewline,
    K::EditIndent,
    K::EditUnindent,
    K::EditBackspace,
    K::EditDelete,
    K::EditDeleteWordLeft,
    K::EditDeleteWordRight,
    K::EditDuplicate,
    K::EditUndo,
    K::EditRedo,
    K::EditSelectAll,
    K::EditCopy,
    K::EditCut,
    K::EditPaste,
    K::CaretLeft,
    K::CaretRight,
    K::CaretUp,
    K::CaretDown,
    K::CaretWordLeft,
    K::CaretWordRight,
    K::CaretLineStart,
    K::CaretLineEnd,
    K::CaretFileStart,
    K::CaretFileEnd,
    K::CaretPageUp,
    K::CaretPageDown,
    K::CaretLeftSelect,
    K::CaretRightSelect,
    K::CaretUpSelect,
    K::CaretDownSelect,
    K::CaretWordLeftSelect,
    K::CaretWordRightSelect,
    K::CaretLineStartSelect,
    K::CaretLineEndSelect,
    K::CaretFileStartSelect,
    K::CaretFileEndSelect,
    K::CaretPageUpSelect,
    K::CaretPageDownSelect,
    K::CaretSelectNext,
    K::CaretDropLast,
    K::CaretSelectEvery,
    K::CaretAddAbove,
    K::CaretAddBelow,
    K::CaretSingle,
];

impl View<Area> for Open {
    fn view(&self, path: &PathBuf, _: &mut Reader) -> AreaView {
        let active = match ViewKind::of(path).edits_text() {
            false => Some(view_area(path.clone())),
            true => self.aside.then(|| preview_area(path.clone())),
        };
        AreaView {
            active,
            keys: Some(Keys {
                context: Context::Editor,
                text: true,
                passing: false,
            }),
            acts: if self.many() { ACTS } else { &ACTS[1..] },
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}
