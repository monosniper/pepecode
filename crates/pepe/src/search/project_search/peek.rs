//! Предпросмотр строки поиска по проекту: вкладка до окошка, временная вкладка файла выбранной
//! строки, нажатия и протяжка в ней.

use std::path::PathBuf;

use pepe_core::Cursor;

use crate::editor::pointer::Clicks;

/// Вкладка, показанная в предпросмотре, и что было до окошка.
#[derive(Debug)]
pub(crate) struct PreviewTab {
    /// Вкладка, показанная до открытия окошка: к ней редактор вернётся при закрытии.
    pub(crate) from: Option<PathBuf>,
    /// Временная вкладка предпросмотра: файл, который открыл предпросмотр.
    pub(crate) temporary: Option<PathBuf>,
    /// Идёт протяжка выделения в предпросмотре.
    pub(crate) dragging: bool,
    /// Нажатия подряд в одно место предпросмотра.
    pub(super) clicks: Clicks<Cursor>,
}

impl crate::search::Search {
    /// Кнопка мыши отпущена: протяжка в предпросмотре закончена.
    pub(crate) fn peek_release(&mut self) {
        if let Some(peek) = &mut self.grep.peek {
            peek.dragging = false;
        }
    }
}
