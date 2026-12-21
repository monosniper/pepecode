//! Область открытого текста: его действия и клавиши.

use std::path::PathBuf;

use pepe_lib::viewers::kind::ViewKind;

use super::open::OpenText;
use crate::{
    exec::{
        ComputeView, TrackingReader,
        input::{Context, K},
        view::{Area, AreaKind, AreaView, KeyHandling},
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

impl ComputeView<Area> for OpenText {
    fn compute_view(&self, path: &PathBuf, _: &mut TrackingReader) -> AreaView {
        let active = match ViewKind::of(path).edits_text() {
            false => Some(view_area(path.clone())),
            true => self.preview_focused.then(|| preview_area(path.clone())),
        };
        AreaView {
            focused_child: active,
            key_handling: Some(KeyHandling {
                context: Context::Editor,
                accepts_text: true,
                sees_unhandled: false,
            }),
            actions: if self.has_multiple_carets() {
                ACTS
            } else {
                &ACTS[1..]
            },
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}
