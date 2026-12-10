//! Нажатия в тексте и колонке знаков: место под указателем, курсор, слово и строка, знаки
//! реализаций, наследования и свёртки.

use crate::paint;

/// Свёрнутое с первой строкой `line` в тексте `editor`.
pub(crate) fn folded(editor: &pepe_core::Editor, line: usize) -> Option<(usize, usize)> {
    let folds = editor.folds();
    let at = folds.binary_search_by_key(&line, |fold| fold.head).ok()?;

    Some((folds[at].head, folds[at].last))
}

/// Свёрнутое или сворачиваемое с первой строкой `line`.
pub(crate) fn fold_span(
    editor: &pepe_core::Editor,
    decor: &paint::TextDecorations,
    line: usize,
) -> Option<(usize, usize)> {
    let foldable = || {
        let at = (decor.foldable)
            .binary_search_by_key(&line, |fold| fold.0)
            .ok()?;

        decor.foldable.get(at).copied()
    };

    folded(editor, line).or_else(foldable)
}
