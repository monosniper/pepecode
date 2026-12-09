//! Предпросмотр строки поиска по проекту: временная вкладка файла выбранной строки, её место
//! под списком, щелчок и протяжка в ней.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Command, Cursor};

use crate::paint::Target;
use crate::{
    app::App,
    editor::{commands::Follow, pointer::Clicks},
};

/// Вкладка, показанная в предпросмотре, и что было до окошка.
pub(crate) struct Peek {
    /// Вкладка, показанная до открытия окошка: к ней редактор вернётся при закрытии.
    pub(crate) from: Option<PathBuf>,
    /// Временная вкладка предпросмотра: файл, который открыл предпросмотр.
    pub(crate) temporary: Option<PathBuf>,
    /// Клавиши у редактора предпросмотра, а не у строки ввода.
    pub(crate) focused: bool,
    /// Идёт протяжка выделения в предпросмотре.
    pub(crate) dragging: bool,
    /// Нажатия подряд в одно место предпросмотра.
    clicks: Clicks<Cursor>,
}

impl App {
    /// Клавиши у редактора предпросмотра.
    pub(crate) fn peeking(&self) -> bool {
        self.grepping()
            && self
                .find
                .grep
                .peek
                .as_ref()
                .is_some_and(|peek| peek.focused)
    }

    /// Окошко открылось: запоминается показанная вкладка.
    pub(crate) fn start_peek(&mut self) {
        if self.find.grep.peek.is_none() {
            let from = self.tabs.shown_path().map(Path::to_owned);
            self.find.grep.peek = Some(Peek {
                from,
                temporary: None,
                focused: false,
                dragging: false,
                clicks: Clicks::default(),
            });
        }
    }

    /// Окошко закрывается, показывается вкладка, бывшая до него: переход к выбранному месту,
    /// если он есть, пойдёт уже от неё и попадёт в историю. `keep` - выбранный файл открыт
    /// насовсем: временная вкладка остаётся обычной. Иначе временная вкладка без правок
    /// закрывается.
    pub(crate) fn end_peek(&mut self, keep: bool) {
        let Some(peek) = self.find.grep.peek.take() else {
            return;
        };
        if keep && let Some(path) = &peek.temporary {
            self.find.grep.loading.remove(path);
        }
        if let Some(path) = peek.temporary.as_ref().filter(|_| !keep) {
            self.drop_if_clean(path);
        }
        match peek.from.as_ref().and_then(|path| self.tabs.index_of(path)) {
            Some(index) => self.show_tab(index),
            None => self.settle(),
        }
    }

    /// Показывает в предпросмотре файл выбранной строки: открытый - его вкладкой, иначе
    /// временной вкладкой предпросмотра, прежняя временная без правок закрывается.
    pub(super) fn peek_line(&mut self) {
        let Some(line) = self.find.grep.lines.get(self.find.grep.picked) else {
            return;
        };
        let (path, start, end) = (
            line.path.clone(),
            Cursor {
                line: line.line,
                column: line.column,
            },
            Cursor {
                line: line.line,
                column: line.column + line.found.1 - line.found.0,
            },
        );
        let Some(peek) = &mut self.find.grep.peek else {
            return;
        };
        peek.focused = false;
        let stale = peek.temporary.take_if(|temporary| *temporary != path);
        if let Some(stale) = stale {
            self.drop_if_clean(&stale);
        }
        self.find.peek_at = Some((path.clone(), start, end));
        match self.tabs.index_of(&path) {
            Some(index) => {
                self.show_tab(index);
                self.place_peek();
            }
            None => {
                if let Some(peek) = &mut self.find.grep.peek {
                    peek.temporary = Some(path.clone());
                }
                // Предпросмотр только читает файл: не переход, клавиши остаются у окошка.
                self.load(path.clone(), None);
                self.find.grep.loading.insert(path);
            }
        }
        self.redraw();
    }

    /// Ставит предпросмотр на найденное: оно выделено, строка - в трети области сверху.
    pub(crate) fn place_peek(&mut self) {
        let shown = self.tabs.shown_path().map(Path::to_owned);
        let Some((_, start, end)) = self
            .find
            .peek_at
            .take_if(|(path, ..)| Some(&*path) == shown.as_ref())
        else {
            return;
        };
        self.apply_silently(
            Command::Place {
                cursor: start,
                select: false,
            },
            Follow::Stay,
        );
        self.apply_silently(
            Command::Place {
                cursor: end,
                select: true,
            },
            Follow::Stay,
        );
        let rows = self.peek_rows() as f64;
        if let Some(editor) = self.tabs.shown_mut() {
            let row = editor.row_of(start.line) as f64;
            editor.apply(Command::Scroll(row - (rows / 3.0).floor() - editor.top()));
            editor.apply(Command::Shift(-editor.left()));
        }
        self.redraw();
    }

    /// Стоит ли указатель над предпросмотром.
    pub(crate) fn over_peek(&self) -> bool {
        self.grepping() && self.mouse.hot() == Target::Peek
    }

    /// Сколько строк видно в предпросмотре и ширина его области, пока окошко открыто.
    pub(crate) fn peek_view(&mut self) -> Option<(usize, usize)> {
        if !self.grepping() {
            return None;
        }
        let (area, scale) = self.pane_frame()?;
        let crate::paint::Area { width, height, .. } = self.painter.peek_area(scale, area)?;

        Some(((height / crate::paint::line_height(scale)).max(1), width))
    }

    /// Сколько строк текста видно в предпросмотре.
    pub(crate) fn peek_rows(&mut self) -> usize {
        let Some((area, scale)) = self.pane_frame() else {
            return 1;
        };

        let line = crate::paint::line_height(scale);

        (self.painter.peek_area(scale, area)).map_or(1, |peek| (peek.height / line).max(1))
    }

    /// Сколько строк списка видно в окошке.
    pub(crate) fn finder_page(&mut self) -> usize {
        let Some((area, scale)) = self.pane_frame() else {
            return 1;
        };

        let modal = self.listing_modal();
        let count = self.find.hits.len();

        self.painter.finder_page(scale, area, (modal, count))
    }

    /// Место в тексте предпросмотра под указателем (граница символов) и символ под ним.
    pub(crate) fn peek_spot(&mut self) -> (Option<Cursor>, Option<Cursor>) {
        let mut found = || {
            let scale = self.pane_frame()?.1;
            let peek = self.painter.hits().find(Target::Peek)?.rect;
            let editor = self.tabs.get(self.tabs.active())?;
            let (x, y) = (
                self.mouse.window().x - f64::from(peek.left),
                self.mouse.window().y - f64::from(peek.top),
            );

            Some(self.painter.peek_locate((x, y), peek.height, scale, editor))
        };

        found().unwrap_or((None, None))
    }

    /// Нажатие в предпросмотре - как в редакторе: курсор встаёт под указатель (с Shift -
    /// выделение до него) и начинается протяжка; второе нажатие подряд в то же место выделяет
    /// слово, третье - строку. Клавиши переходят к предпросмотру.
    pub(super) fn peek_click(&mut self) -> bool {
        let (Some(cursor), letter) = self.peek_spot() else {
            return true;
        };
        let now = Instant::now();
        let Some(peek) = &mut self.find.grep.peek else {
            return true;
        };
        let clicks = peek.clicks.press(now, cursor);
        peek.focused = true;
        let dragging = self.click_text(cursor, letter, clicks);
        if let Some(peek) = &mut self.find.grep.peek {
            peek.dragging = dragging;
        }
        self.redraw();

        true
    }

    /// Указатель двинулся при зажатой кнопке в предпросмотре: выделение тянется за ним.
    pub(crate) fn peek_drag(&mut self) {
        if !self
            .find
            .grep
            .peek
            .as_ref()
            .is_some_and(|peek| peek.dragging)
        {
            return;
        }
        if let (Some(cursor), _) = self.peek_spot() {
            self.apply_silently(
                Command::Place {
                    cursor,
                    select: true,
                },
                Follow::Stay,
            );
        }
    }

    /// Кнопка мыши отпущена: протяжка в предпросмотре закончена.
    pub(crate) fn peek_release(&mut self) {
        if let Some(peek) = &mut self.find.grep.peek {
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
        app.find.grep.lines = vec![
            found(a.clone(), "a.txt".into(), 0, "a", 0, 1),
            found(b.clone(), "b.txt".into(), 0, "b", 0, 1),
        ]
        .into();
        app.start_peek();
        app.peek_line();
        app.find.grep.picked = 1;
        app.peek_line();
        app.show(pepe_core::Buffer::open(&b).unwrap());
        app.show(pepe_core::Buffer::open(&a).unwrap());
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.tabs[app.tabs.active()].buffer().path(), b);
        app.find.grep.picked = 0;
        app.peek_line();
        assert!(app.tabs.is_empty());
        app.end_peek(false);
        app.show(pepe_core::Buffer::open(&a).unwrap());
        assert!(app.tabs.is_empty());
    }
}
