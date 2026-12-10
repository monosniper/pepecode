//! Вкладки и раскрытые каталоги в тексте сеанса проекта.

use crate::{editor::Tabs, files::Files, project::session::entry};

impl Tabs {
    /// Вкладки в тексте сеанса: панели, кодировки, перенос строк, показанные, доля левой.
    pub(crate) fn session_text(&self) -> Vec<u8> {
        let mut text = Vec::new();
        let len = self.len();
        for (kind, right) in [("tab", false), ("side", true)] {
            let span = self.panes().span(right, len);
            let paths = self[span].iter().map(|editor| editor.buffer().path());
            text.extend(paths.flat_map(|path| entry(kind, path)));
        }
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
        let shown = [
            ("shown", Some(self.active())),
            ("other", self.panes().shown_other()),
        ];
        for (kind, index) in shown {
            let editor = index.and_then(|index| self.get(index));
            text.extend(
                editor
                    .into_iter()
                    .flat_map(|editor| entry(kind, editor.buffer().path())),
            );
        }
        if self.panes().cut.is_some() {
            text.extend(format!("share {}\n", self.panes().share).into_bytes());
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
