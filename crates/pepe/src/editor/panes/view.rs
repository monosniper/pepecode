//! Чтение `Panes` кадром.

use std::{
    ops::Index,
    path::{Path, PathBuf},
};

use super::{Panes, Sides, TabDrag, TabDragAnimation};

impl Index<usize> for Panes {
    type Output = Path;

    fn index(&self, index: usize) -> &Path {
        &self.tabs[index]
    }
}

impl Panes {
    /// Файлы вкладок по порядку.
    pub(crate) fn tabs(&self) -> &[PathBuf] {
        &self.tabs
    }

    pub(crate) fn len(&self) -> usize {
        self.tabs.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// Файл вкладки `index`.
    pub(crate) fn get(&self, index: usize) -> Option<&Path> {
        self.tabs.get(index).map(PathBuf::as_path)
    }

    pub(crate) fn index_of(&self, path: &Path) -> Option<usize> {
        self.tabs.iter().position(|tab| tab == path)
    }

    /// Номер показанной вкладки, которая принимает клавиши.
    pub(crate) fn active(&self) -> usize {
        self.active
    }

    /// Файл показанной вкладки, которая принимает клавиши.
    pub(crate) fn shown(&self) -> Option<&Path> {
        self.get(self.active)
    }

    /// Файл показанной вкладки другой панели.
    pub(crate) fn shown_other(&self) -> Option<&Path> {
        self.get(self.sides.shown_other()?)
    }

    pub(crate) fn sides(&self) -> &Sides {
        &self.sides
    }

    /// Верхний видимый ряд вкладок своей панели.
    pub(crate) fn top(&self) -> usize {
        self.top
    }

    /// Вкладки во время протяжки и после неё.
    pub(crate) fn tab_animation(&self) -> &TabDragAnimation {
        &self.tab_animation
    }

    /// Нажатая мышью вкладка.
    pub(crate) fn tab_drag(&self) -> Option<&TabDrag> {
        self.drag.as_ref()
    }

    /// Клавиши у панели файлов.
    pub(crate) fn browsing(&self) -> bool {
        self.browsing
    }

    /// Число рядов вкладок на экране своей панели и другой, по раскладке последнего кадра.
    pub(crate) fn rows(&self) -> (usize, usize) {
        self.rows
    }
}
