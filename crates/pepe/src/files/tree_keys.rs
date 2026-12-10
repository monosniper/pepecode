//! Клавиши дерева панели файлов: ход по строкам, выделение с Shift, раскрытие и сворачивание
//! каталогов, переход к родителю.

use winit::keyboard::{Key, NamedKey};

use crate::files::Files;

/// Что делать после клавиши в дереве.
#[derive(Debug, PartialEq)]
pub(crate) enum TreeStep {
    /// Выбор сдвинулся: выбранная строка показывается.
    Moved,
    /// Раскрыть, свернуть каталог строки или открыть её файл.
    Enter(usize),
    /// Открыть выбранное в соседней панели.
    Aside,
    /// Клавиши - редактору.
    Escape,
    Nothing,
}

impl Files {
    /// Клавиша `key` дерева; `shift` - с Shift, `page` - строк на страницу.
    pub(crate) fn tree_key(&mut self, key: NamedKey, shift: bool, page: usize) -> TreeStep {
        let row = self.tree().selected();
        let node = row.and_then(|row| self.tree().nodes().get(row));
        let folder = node.map(|node| (node.dir, node.open));
        let shape = (self.tree().nodes().len(), page);
        let named = Key::Named(key);
        let moved = match row {
            Some(row) => crate::editor::keys::pick(&named, row, shape, true, |_| false),
            // Без выбранной строки любая клавиша списка выбирает первую.
            None => crate::editor::keys::pick(&named, 0, shape, true, |_| false).map(|_| 0),
        };
        match (key, row) {
            _ if let Some(moved) = moved
                && shift =>
            {
                self.extend(moved)
            }
            _ if let Some(moved) = moved => self.select(moved),
            (NamedKey::Escape, _) => return TreeStep::Escape,
            (NamedKey::Enter, Some(_)) if shift => return TreeStep::Aside,
            (NamedKey::Enter, Some(row)) => return TreeStep::Enter(row),
            // Вправо: свёрнутый каталог раскрывается, с раскрытого выбор идёт внутрь.
            (NamedKey::ArrowRight, Some(row)) if folder == Some((true, false)) => {
                return TreeStep::Enter(row);
            }
            (NamedKey::ArrowRight, Some(row)) if self.tree().parent(row + 1) == Some(row) => {
                self.step(1);
            }
            // Влево: раскрытый каталог сворачивается, с остальных строк выбор идёт на их каталог.
            (NamedKey::ArrowLeft, Some(row)) if folder == Some((true, true)) => {
                return TreeStep::Enter(row);
            }
            (NamedKey::ArrowLeft, Some(row)) => {
                if let Some(parent) = self.tree().parent(row) {
                    self.select(parent);
                }
            }
            _ => return TreeStep::Nothing,
        }
        // Клавиши показывают выбранную строку: оставшийся доезд колеса её не уносит.
        self.stop_scroll();

        TreeStep::Moved
    }
}
