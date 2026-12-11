//! Чтение `Texts` для старого пути ввода и кадра.

use std::path::PathBuf;

use pepe_core::Editor;
use pepe_ui::paint::DocBlock;

use super::Texts;

impl Texts {
    /// Строки кода мест `places` из открытых текстов; `None` - файл не открыт или строки в нём
    /// нет.
    pub(crate) fn known_lines(
        &self,
        places: &[(PathBuf, pepe_core::Cursor)],
    ) -> Vec<Option<String>> {
        (places.iter())
            .map(|(file, place)| {
                let buffer = self.get(file)?.buffer();
                (place.line < buffer.line_count()).then(|| {
                    buffer
                        .line(place.line, 0..buffer.line_len(place.line))
                        .into_owned()
                })
            })
            .collect()
    }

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
