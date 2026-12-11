//! Предпросмотр строки поиска по проекту: временная вкладка файла выбранной строки, её место
//! под списком, щелчок и протяжка в ней.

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
    /// Клавиши у редактора предпросмотра, а не у строки ввода.
    pub(crate) focused: bool,
    /// Идёт протяжка выделения в предпросмотре.
    pub(crate) dragging: bool,
    /// Нажатия подряд в одно место предпросмотра.
    pub(super) clicks: Clicks<Cursor>,
}

impl crate::search::Search {
    /// Клавиши у редактора предпросмотра; `grepping` - окошко поиска по проекту открыто.
    pub(crate) fn peeking(&self, grepping: bool) -> bool {
        grepping && self.grep.peek.as_ref().is_some_and(|peek| peek.focused)
    }
    /// Кнопка мыши отпущена: протяжка в предпросмотре закончена.
    pub(crate) fn peek_release(&mut self) {
        if let Some(peek) = &mut self.grep.peek {
            peek.dragging = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::scan::found;
    use std::fs;

    #[test]
    fn peek_shows_only_the_file_it_still_points_at() {
        let dir = crate::infra::util::TempDir::new("peek");
        let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
        fs::write(&a, "a\n").unwrap();
        fs::write(&b, "b\n").unwrap();
        let (mut app, _events) = crate::app::tests::headless();
        app.parts.search.grep.lines = vec![
            found(a.clone(), "a.txt".into(), 0, "a", 0, 1),
            found(b.clone(), "b.txt".into(), 0, "b", 0, 1),
        ]
        .into();
        app.start_peek();
        app.peek_line();
        app.parts.search.grep.picked = 1;
        app.peek_line();
        crate::app::tests::loaded(&mut app, pepe_core::Buffer::open(&b).unwrap());
        crate::app::tests::loaded(&mut app, pepe_core::Buffer::open(&a).unwrap());
        assert_eq!(app.parts.panes.len(), 1);
        assert_eq!(
            crate::app::tests::tab(&app, app.parts.panes.active())
                .buffer()
                .path(),
            b
        );
        app.parts.search.grep.picked = 0;
        app.peek_line();
        assert!(app.parts.panes.is_empty());
        app.end_peek(false);
        crate::app::tests::loaded(&mut app, pepe_core::Buffer::open(&a).unwrap());
        assert!(app.parts.panes.is_empty());
    }
}
