//! Чтение `Texts` для старого пути ввода и кадра.

use pepe_core::Editor;
use pepe_ui::paint::DocBlock;

use super::Texts;

impl Texts {
    /// Правится ли показанный текст: область не закрыта экраном настроек, текст правится.
    pub(crate) fn editable(&self) -> bool {
        (self.shown.as_deref()).is_some_and(|path| !self.covered && self.edits(path))
    }

    /// Есть ли у показанного текста докблоки и показаны ли они исходным текстом.
    pub(crate) fn docs_raw(&self) -> Option<bool> {
        self.docs.get(self.shown.as_ref()?).copied()
    }
}

/// Показан ли блок `block` оформленным в редакторе `editor`.
pub(super) fn rendered(editor: &Editor, block: &DocBlock) -> bool {
    (editor.folds())
        .iter()
        .any(|fold| (fold.head, fold.last) == (block.head, block.last) && fold.rows > 1)
}
