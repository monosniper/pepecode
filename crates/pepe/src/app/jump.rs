//! Переходы к месту: показ файла с курсором на нужном месте и история переходов.

use std::path::PathBuf;

use pepe_core::{Command, Cursor};

use super::{App, Follow};

/// Сколько мест помнит история переходов.
const HISTORY: usize = 100;

/// История переходов и место, на которое встанет курсор открываемого файла.
#[derive(Default)]
pub(super) struct History {
    /// История переходов: места, к которым можно вернуться, и места, с которых вернулись.
    pub(super) back: Vec<(PathBuf, Cursor)>,
    pub(super) forward: Vec<(PathBuf, Cursor)>,
    /// Идёт переход по истории: он сам в неё не записывается.
    pub(super) traveling: bool,
    /// Место, на которое курсор встанет после открытия файла.
    pub(super) landing: Option<Landing>,
}

/// Файл и место в нём; позиция в строке от языкового сервера - в единицах UTF-16.
pub(super) struct Landing {
    path: PathBuf,
    cursor: Cursor,
    utf16: bool,
}

impl App {
    /// Показывает файл `path`, а в нём ставит курсор на место `place`.
    pub(super) fn go(&mut self, path: PathBuf, place: Option<Cursor>) {
        self.go_to(path, place, false);
    }

    /// Показывает файл `path` с курсором на месте `place` из ответа языкового сервера.
    pub(super) fn go_served(&mut self, path: PathBuf, place: Cursor) {
        self.go_to(path, Some(place), true);
    }

    fn go_to(&mut self, path: PathBuf, place: Option<Cursor>, utf16: bool) {
        self.trace();
        // Место прошлого открытия, которое не состоялось, забывается.
        self.history.landing = place.map(|cursor| Landing {
            path: path.clone(),
            cursor,
            utf16,
        });
        self.focus(false);
        self.show_at(path);
    }

    /// Показывает файл `path`: открытый - сразу с курсором на месте перехода, иначе читает.
    fn show_at(&mut self, path: PathBuf) {
        match self.tab_of(&path) {
            Some(index) => {
                self.activate(index);
                self.land();
            }
            None => self.open_file(path),
        }
    }

    /// Ставит курсор на место, ради которого открывали показанный файл.
    pub(super) fn land(&mut self) {
        let Some(editor) = self.tabs.get(self.active) else {
            return;
        };
        let shown = editor.buffer().path();
        let Some(landing) = (self.history.landing).take_if(|landing| landing.path == shown) else {
            return;
        };
        let cursor = match landing.utf16 {
            true => crate::lsp::cursor(editor.buffer(), landing.cursor.line, landing.cursor.column),
            false => landing.cursor,
        };
        let select = false;
        self.apply_silently(Command::Place { cursor, select }, Follow::Reveal);
        // Место перехода встаёт в середину экрана, если оно не видно целиком с запасом:
        // у самого края его не видно в окружении.
        if let (Some(surface), Some(editor)) = (&self.surface, self.tabs.get_mut(self.active)) {
            let page = super::rows(surface.window(), self.split) as f64;
            let row = editor.row_of(editor.cursor().line) as f64;
            let edge = (page / 4.0).floor();
            if row < editor.top() + edge || row > editor.top() + page - 1.0 - edge {
                editor.apply(Command::Scroll(row - (page / 2.0).floor() - editor.top()));
                self.redraw();
            }
        }
    }

    /// Запоминает показанное место, чтобы к нему можно было вернуться.
    pub(super) fn trace(&mut self) {
        // Переходы предпросмотра поиска по проекту в историю не попадают.
        let quiet = self.history.traveling || self.grepping();
        let Some(editor) = self.tabs.get(self.active).filter(|_| !quiet) else {
            return;
        };
        let place = (editor.buffer().path().to_owned(), editor.cursor());
        if self.history.back.last() != Some(&place) {
            self.history.back.push(place);
            self.history.forward.clear();
            // История не растёт без конца: самое давнее место забывается.
            if self.history.back.len() > HISTORY {
                self.history.back.remove(0);
            }
        }
    }

    /// Кнопки мыши "назад" и "вперёд", Alt+влево и Alt+вправо: возвращает к прошлому месту
    /// (`backward`) или к тому, с которого вернулись.
    pub(super) fn travel(&mut self, backward: bool) {
        let here = self
            .tabs
            .get(self.active)
            .map(|editor| (editor.buffer().path().to_owned(), editor.cursor()));
        let (from, to) = match backward {
            true => (&mut self.history.back, &mut self.history.forward),
            false => (&mut self.history.forward, &mut self.history.back),
        };
        // Место, на котором и так стоит курсор, пропускается.
        while from
            .last()
            .is_some_and(|place| Some(place) == here.as_ref())
        {
            from.pop();
        }
        let Some((path, cursor)) = from.pop() else {
            return;
        };
        to.extend(here);
        self.history.landing = Some(Landing {
            path: path.clone(),
            cursor,
            utf16: false,
        });
        self.focus(false);
        self.history.traveling = true;
        self.show_at(path);
        self.history.traveling = false;
    }
}
