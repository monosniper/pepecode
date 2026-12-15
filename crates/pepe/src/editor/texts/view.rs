//! Чтение `Texts` для старого пути ввода, кадра и своей части сеанса.

use std::path::{Path, PathBuf};

use pepe_core::Editor;
use pepe_ui::paint::DocBlock;

use super::Texts;
use pepe_lib::session::places::Placement;
use pepe_lib::session::places::{entry, place_entry};

impl Texts {
    /// Текст файла `path`.
    pub(crate) fn get(&self, path: &Path) -> Option<&Editor> {
        self.list
            .iter()
            .find(|editor| editor.buffer().path() == path)
    }

    /// Текст файла `path`, если путь есть и текст открыт.
    pub(crate) fn at(&self, path: Option<&Path>) -> Option<&Editor> {
        self.get(path?)
    }

    /// Показанный текст с клавишами.
    pub(crate) fn shown(&self) -> Option<&Editor> {
        self.get(self.shown.as_deref()?)
    }

    /// Открытые тексты; порядок - не порядок вкладок.
    pub(crate) fn iter(&self) -> std::slice::Iter<'_, Editor> {
        self.list.iter()
    }

    /// Тексты вкладок `paths` в их порядке.
    pub(crate) fn ordered<'a>(&'a self, paths: &[PathBuf]) -> Vec<&'a Editor> {
        paths.iter().filter_map(|path| self.get(path)).collect()
    }

    /// Правится ли показанный текст: область не закрыта экраном настроек, текст правится.
    pub(crate) fn editable(&self) -> bool {
        (self.shown.as_deref()).is_some_and(|path| !self.covered && self.edits(path))
    }

    /// Ползунок полосы прокрутки держат мышью.
    pub(crate) fn thumb_held(&self) -> bool {
        self.grip.is_some()
    }

    /// Есть ли у показанного текста докблоки и показаны ли они исходным текстом.
    pub(crate) fn docs_raw(&self) -> Option<bool> {
        self.docs.get(self.shown.as_ref()?).copied()
    }

    /// Часть сеанса: кодировки текстов не в UTF-8, перенос у текстов, где его переключали,
    /// места открытых текстов.
    pub(crate) fn session_part(&self) -> Vec<u8> {
        let mut text = Vec::new();
        for editor in self.iter() {
            let (encoding, path) = (editor.buffer().encoding(), editor.buffer().path());
            if encoding != pepe_core::Encoding::UTF8 {
                let kind = format!("encoding {}", encoding.name().replace(' ', "_"));
                text.extend(entry(&kind, path));
            }
        }
        for (path, on) in self.wrap_states() {
            text.extend(entry(if on { "wrap on" } else { "wrap off" }, path));
        }
        for editor in self.iter() {
            if let Some(placement) = Placement::of(editor) {
                text.extend(place_entry(editor.buffer().path(), &placement));
            }
        }

        text
    }
}

/// Показан ли блок `block` оформленным в редакторе `editor`.
pub(super) fn rendered(editor: &Editor, block: &DocBlock) -> bool {
    (editor.folds())
        .iter()
        .any(|fold| (fold.head, fold.last) == (block.head, block.last) && fold.rows > 1)
}
