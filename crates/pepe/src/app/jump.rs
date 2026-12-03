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
    /// Файл и место в нём, на которое курсор встанет после открытия.
    pub(super) landing: Option<(PathBuf, Cursor)>,
}

impl App {
    /// Показывает файл `path`, а в нём ставит курсор на место `place`.
    pub(super) fn go(&mut self, path: PathBuf, place: Option<Cursor>) {
        self.trace();
        // Место прошлого открытия, которое не состоялось, забывается.
        self.history.landing = place.map(|place| (path.clone(), place));
        self.focus(false);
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
        let shown = self
            .tabs
            .get(self.active)
            .map(|editor| editor.buffer().path());
        if let Some((_, cursor)) = self
            .history
            .landing
            .take_if(|(path, _)| shown == Some(path))
        {
            let select = false;
            self.act(Command::Place { cursor, select }, Follow::Reveal);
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
        self.history.landing = Some((path.clone(), cursor));
        self.focus(false);
        self.history.traveling = true;
        match self.tab_of(&path) {
            Some(index) => {
                self.activate(index);
                self.land();
            }
            None => self.open_file(path),
        }
        self.history.traveling = false;
    }
}
