//! Вкладки, тексты и раскрытые каталоги в тексте сеанса проекта.

use crate::{
    editor::{Panes, Texts},
    files::Files,
    project::session::entry,
};

impl Panes {
    /// Вкладки в тексте сеанса: панели, показанные, доля левой.
    pub(crate) fn session_text(&self) -> Vec<u8> {
        let mut text = Vec::new();
        for (kind, right) in [("tab", false), ("side", true)] {
            let span = self.sides().span(right, self.len());
            text.extend(self.tabs()[span].iter().flat_map(|path| entry(kind, path)));
        }
        for (kind, path) in [("shown", self.shown()), ("other", self.shown_other())] {
            text.extend(path.into_iter().flat_map(|path| entry(kind, path)));
        }
        if self.sides().cut.is_some() {
            text.extend(format!("share {}\n", self.sides().share).into_bytes());
        }

        text
    }
}

impl Texts {
    /// Тексты в тексте сеанса: кодировки, перенос строк.
    pub(crate) fn session_text(&self) -> Vec<u8> {
        let mut text = Vec::new();
        let encoded = (self.iter())
            .map(|editor| (editor.buffer().encoding(), editor.buffer().path()))
            .filter(|(encoding, _)| *encoding != pepe_core::Encoding::UTF8);
        for (encoding, path) in encoded {
            let kind = format!("encoding {}", encoding.name().replace(' ', "_"));
            text.extend(entry(&kind, path));
        }
        for (path, on) in self.wrap_states() {
            text.extend(entry(if on { "wrap on" } else { "wrap off" }, path));
        }

        text
    }
}

impl Files {
    /// Раскрытые каталоги дерева в тексте сеанса.
    pub(crate) fn session_text(&self) -> Vec<u8> {
        let tree = self.tree();
        let dirs = (tree.nodes().iter()).filter(|node| node.dir && node.open);
        let dirs = (dirs.map(|node| node.path.as_path())).chain(tree.open_inside_collapsed());

        dirs.flat_map(|dir| entry("dir", dir)).collect()
    }
}
