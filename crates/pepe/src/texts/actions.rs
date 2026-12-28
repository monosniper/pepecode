//! Область открытого текста: какие действия и клавиши она принимает.

use std::path::PathBuf;

use pepe_lib::viewers::kind::ContentKind;

use super::open::OpenText;
use crate::{
    diffs::view::diff_area,
    exec::{
        ComputeView, TrackingReader,
        input::{Context, KeyAction},
        view::{Area, AreaKind, AreaView, KeyHandling},
    },
    preview::view::preview_area,
    viewers::view::viewer_area,
};

/// Действия текста; первое доступно, только если курсоров несколько.
const ACTS: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::FileSave,
    KeyAction::CodeFixes,
    KeyAction::EditNewline,
    KeyAction::EditIndent,
    KeyAction::EditUnindent,
    KeyAction::EditBackspace,
    KeyAction::EditDelete,
    KeyAction::EditDeleteWordLeft,
    KeyAction::EditDeleteWordRight,
    KeyAction::EditDuplicate,
    KeyAction::EditComment,
    KeyAction::EditMoveLineUp,
    KeyAction::EditMoveLineDown,
    KeyAction::EditUndo,
    KeyAction::EditRedo,
    KeyAction::EditSelectAll,
    KeyAction::EditCopy,
    KeyAction::EditCut,
    KeyAction::EditPaste,
    KeyAction::CaretLeft,
    KeyAction::CaretRight,
    KeyAction::CaretUp,
    KeyAction::CaretDown,
    KeyAction::CaretWordLeft,
    KeyAction::CaretWordRight,
    KeyAction::CaretLineStart,
    KeyAction::CaretLineEnd,
    KeyAction::CaretFileStart,
    KeyAction::CaretFileEnd,
    KeyAction::CaretPageUp,
    KeyAction::CaretPageDown,
    KeyAction::CaretLeftSelect,
    KeyAction::CaretRightSelect,
    KeyAction::CaretUpSelect,
    KeyAction::CaretDownSelect,
    KeyAction::CaretWordLeftSelect,
    KeyAction::CaretWordRightSelect,
    KeyAction::CaretLineStartSelect,
    KeyAction::CaretLineEndSelect,
    KeyAction::CaretFileStartSelect,
    KeyAction::CaretFileEndSelect,
    KeyAction::CaretPageUpSelect,
    KeyAction::CaretPageDownSelect,
    KeyAction::CaretSelectNext,
    KeyAction::CaretDropLast,
    KeyAction::CaretSelectEvery,
    KeyAction::CaretAddAbove,
    KeyAction::CaretAddBelow,
    KeyAction::CaretSingle,
];

impl ComputeView<Area> for OpenText {
    fn compute_view(&self, path: &PathBuf, _: &mut TrackingReader) -> AreaView {
        let focused_child = match self.content_kind(path) {
            ContentKind::GitPage => Some(diff_area(path.clone())),
            kind if !kind.edits_text() => Some(viewer_area(path.clone())),
            _ => self.preview_focused.then(|| preview_area(path.clone())),
        };
        AreaView {
            focused_child,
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
