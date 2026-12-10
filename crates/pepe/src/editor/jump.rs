//! Переходы к месту: показ файла с курсором на нужном месте и история переходов.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use pepe_core::{Command, Cursor};

use crate::{app::App, editor::commands::ScrollAfter, search::prompt::PromptKind};

/// Сколько мест помнит история переходов.
const HISTORY: usize = 100;

/// История переходов и место, на которое встанет курсор открываемого файла.
#[derive(Default)]
pub(crate) struct History {
    /// История переходов: места, к которым можно вернуться, и места, с которых вернулись.
    pub(super) back: Vec<(PathBuf, Cursor)>,
    pub(super) forward: Vec<(PathBuf, Cursor)>,
    /// Файлы, которые открываются переходом по истории или из сеанса: их показ в историю
    /// не записывается.
    pub(super) skip_history: HashSet<PathBuf>,
    /// Место, на которое курсор встанет после открытия файла.
    pub(super) jump_target: Option<JumpTarget>,
}

/// Файл и место в нём; позиция в строке от языкового сервера - в единицах UTF-16.
pub(crate) struct JumpTarget {
    path: PathBuf,
    cursor: Cursor,
    utf16: bool,
}

/// Место в файле.
type Place = (PathBuf, Cursor);

impl History {
    /// Запоминает место `place`, с которого ушли; путь "вперёд" после этого забывается.
    pub(crate) fn record(&mut self, place: Place) {
        if self.back.last() == Some(&place) {
            return;
        }
        self.back.push(place);
        self.forward.clear();
        // История не растёт без конца: самое давнее место забывается.
        if self.back.len() > HISTORY {
            self.back.remove(0);
        }
    }

    /// Шаг назад (`backward`) или вперёд от места `here`: место, к которому идти; `here`
    /// встаёт в обратный путь.
    pub(crate) fn step(&mut self, backward: bool, here: Option<Place>) -> Option<Place> {
        let (from, to) = match backward {
            true => (&mut self.back, &mut self.forward),
            false => (&mut self.forward, &mut self.back),
        };
        // Место, на котором и так стоит курсор, пропускается.
        while from
            .last()
            .is_some_and(|place| Some(place) == here.as_ref())
        {
            from.pop();
        }
        let place = from.pop()?;
        to.extend(here);

        Some(place)
    }

    /// Файл или каталог `old` переименован в `new`: места в нём ведут по новому пути.
    pub(crate) fn moved(&mut self, old: &Path, new: &Path) {
        for (path, _) in self.back.iter_mut().chain(&mut self.forward) {
            if let Some(moved) = crate::infra::util::moved(path, old, new) {
                *path = moved;
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        self.back.clear();
        self.forward.clear();
        self.skip_history.clear();
    }
}

/// Как идти к месту.
#[derive(Clone, Copy, Default)]
pub(crate) struct JumpOptions {
    /// Позиция в строке от языкового сервера - в единицах UTF-16.
    pub(crate) utf16: bool,
    /// Файл показывается в соседней панели.
    pub(crate) aside: bool,
    /// Уход с показанного места в историю не пишется: переход по истории, вкладки сеанса.
    pub(crate) skip_history: bool,
}

impl App {
    /// Показывает файл `path`, а в нём ставит курсор на место `place`.
    pub(crate) fn go(&mut self, path: PathBuf, place: Option<Cursor>) {
        self.go_to(path, place, JumpOptions::default());
    }

    /// Показывает файл `path` с курсором на месте `place` из ответа языкового сервера.
    pub(crate) fn go_served(&mut self, path: PathBuf, place: Cursor) {
        let how = JumpOptions {
            utf16: true,
            ..JumpOptions::default()
        };
        self.go_to(path, Some(place), how);
    }

    /// Открыть файл и перейти к месту - единственная точка: история, место курсора, соседняя
    /// панель, клавиши редактору. Недоделанный прежний переход (файл ещё читается) забывается.
    pub(crate) fn go_to(&mut self, path: PathBuf, place: Option<Cursor>, how: JumpOptions) {
        if !how.skip_history {
            self.trace();
        }
        self.history.jump_target = place.map(|cursor| JumpTarget {
            path: path.clone(),
            cursor,
            utf16: how.utf16,
        });
        self.tabs.panes.aside = how.aside.then(|| path.clone());
        self.focus(false);
        match self.tabs.index_of(&path) {
            Some(index) => {
                let index = self.aside_open(index);
                match how.skip_history {
                    true => self.show_tab(index),
                    false => self.switch_tab(index),
                }
                self.place_caret_at_target();
            }
            None => {
                if how.skip_history {
                    self.history.skip_history.insert(path.clone());
                }
                self.load(path, None);
            }
        }
    }

    /// Ставит курсор на место, ради которого открывали показанный файл.
    pub(crate) fn place_caret_at_target(&mut self) {
        let Some(editor) = self.tabs.list.get(self.tabs.active) else {
            return;
        };
        let shown = editor.buffer().path();
        let Some(landing) = (self.history.jump_target).take_if(|landing| landing.path == shown)
        else {
            return;
        };
        let cursor = match landing.utf16 {
            true => crate::lsp::cursor(editor.buffer(), landing.cursor.line, landing.cursor.column),
            false => landing.cursor,
        };
        self.put(cursor, None, true);
    }

    /// Переход к месту показанного файла (отметка ошибки, F7, крошки, поиск в файле): уход
    /// записывается в историю, курсор встаёт на `start`, а с `end` - выделяет до него. С
    /// `center` строка места встаёт в середину экрана, без него - только если её не видно.
    pub(crate) fn reach(&mut self, start: Cursor, end: Option<Cursor>, center: bool) {
        self.trace();
        self.put(start, end, center);
    }

    fn put(&mut self, start: Cursor, end: Option<Cursor>, center: bool) {
        let place = |cursor, select| Command::Place { cursor, select };
        match end {
            Some(end) => {
                self.apply_silently(place(start, false), ScrollAfter::Stay);
                self.apply_silently(place(end, true), ScrollAfter::Reveal);
            }
            None => self.apply_silently(place(start, false), ScrollAfter::Reveal),
        }
        if let (Some(surface), Some(editor)) =
            (&self.surface, self.tabs.list.get_mut(self.tabs.active))
        {
            let page = crate::editor::layout::rows(surface.window(), self.split);
            let row = editor.row_at(editor.cursor());
            if let Some(top) = landing_top(row, editor.rows(), page, editor.top(), center) {
                editor.apply(Command::Scroll(top - editor.top()));
                self.redraw();
            }
        }
    }

    /// Запоминает показанное место, чтобы к нему можно было вернуться.
    pub(crate) fn trace(&mut self) {
        // Переходы предпросмотра поиска по проекту и шаги поиска в файле в историю не
        // попадают: поиск в файле записывает место, с которого начался.
        if self.find.grepping() || self.find.asking(&[PromptKind::Find]) {
            return;
        }
        if let Some(editor) = self.tabs.shown() {
            let place = (editor.buffer().path().to_owned(), editor.cursor());
            self.history.record(place);
        }
    }

    /// Кнопки мыши "назад" и "вперёд", Alt+влево и Alt+вправо: возвращает к прошлому месту
    /// (`backward`) или к тому, с которого вернулись.
    pub(crate) fn go_back_or_forward(&mut self, backward: bool) {
        let here = self
            .tabs
            .get(self.tabs.active)
            .map(|editor| (editor.buffer().path().to_owned(), editor.cursor()));
        let Some((path, cursor)) = self.history.step(backward, here) else {
            return;
        };
        let how = JumpOptions {
            skip_history: true,
            ..JumpOptions::default()
        };
        self.go_to(path, Some(cursor), how);
    }
}

/// Верх экрана после перехода к строке `row` файла в `rows` строк при экране в `page` строк
/// и верхе `top`; `None` - экран остаётся. С `center` строка встаёт в середину, без него - только
/// если её не видно целиком с запасом в четверть экрана. У начала и конца файла экран не уходит
/// за край: первая строка не ниже верха, последняя не выше низа.
fn landing_top(row: usize, rows: usize, page: usize, top: f64, center: bool) -> Option<f64> {
    let (row, page) = (row as f64, page as f64);
    let edge = (page / 4.0).floor();
    if !center && row >= top + edge && row <= top + page - 1.0 - edge {
        return None;
    }
    let last = (rows as f64 - page).max(0.0);
    let middle = (row - (page / 2.0).floor()).clamp(0.0, last);

    (middle != top).then_some(middle)
}

impl crate::app::Component for History {
    fn name(&self) -> &'static str {
        "history"
    }

    fn next_deadline(&self) -> Option<std::time::Instant> {
        None
    }

    fn on_deadline(&mut self, _: std::time::Instant, _: &mut crate::app::Effects) {}

    /// Ждущий открытия файла переход забывается; история остаётся.
    fn reset_after_panic(&mut self, _: &mut crate::app::Effects) {
        self.jump_target = None;
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use pepe_core::Buffer;

    use super::*;
    use crate::app::tests::{headless, with_tab};

    fn place(name: &str, line: usize) -> Place {
        (PathBuf::from(name), Cursor { line, column: 0 })
    }

    /// Буфер файла `name` во временном каталоге, как его прислал бы поток чтения.
    fn read(name: &str) -> Buffer {
        let dir = crate::infra::util::TempDir::new("jump");
        let path = dir.join(name);
        fs::write(&path, "a\nb\nc\n").unwrap();

        Buffer::open(&path).unwrap()
    }

    #[test]
    fn jump_puts_the_line_in_the_middle_but_not_past_the_file_edges() {
        // Экран в 20 строк, файл в 100.
        assert_eq!(landing_top(50, 100, 20, 0.0, true), Some(40.0));
        // Видимое место тоже встаёт в середину.
        assert_eq!(landing_top(5, 100, 20, 0.0, true), None);
        assert_eq!(landing_top(12, 100, 20, 0.0, true), Some(2.0));
        assert_eq!(landing_top(55, 100, 20, 40.0, true), Some(45.0));
        // У конца файла последняя строка остаётся внизу экрана.
        assert_eq!(landing_top(98, 100, 20, 0.0, true), Some(80.0));
        // Файл короче экрана не прокручивается.
        assert_eq!(landing_top(8, 10, 20, 0.0, true), None);
        assert_eq!(landing_top(8, 10, 20, 3.0, true), Some(0.0));
    }

    #[test]
    fn find_in_file_keeps_the_screen_while_the_place_is_well_visible() {
        assert_eq!(landing_top(12, 100, 20, 0.0, false), None);
        // У края экрана и за ним - в середину.
        assert_eq!(landing_top(17, 100, 20, 0.0, false), Some(7.0));
        assert_eq!(landing_top(70, 100, 20, 0.0, false), Some(60.0));
    }

    #[test]
    fn renamed_directory_moves_places_in_history() {
        let mut history = History::default();
        history.record(place("/p/dir/a.rs", 3));
        history.record(place("/p/other.rs", 1));
        history.moved(Path::new("/p/dir"), Path::new("/p/renamed"));
        assert_eq!(history.step(true, None), Some(place("/p/other.rs", 1)));
        assert_eq!(history.step(true, None), Some(place("/p/renamed/a.rs", 3)));
        history.record(place("/p/one.rs", 0));
        history.moved(Path::new("/p/one.rs"), Path::new("/p/two.rs"));
        assert_eq!(history.step(true, None), Some(place("/p/two.rs", 0)));
    }

    #[test]
    fn history_forgets_oldest_place_past_limit() {
        let mut history = History::default();
        for line in 0..=HISTORY {
            history.record(place("a", line));
        }
        assert_eq!(history.back.len(), HISTORY);
        assert_eq!(history.back[0], place("a", 1));
    }

    #[test]
    fn step_skips_current_place_and_keeps_way_back() {
        let mut history = History::default();
        history.record(place("a", 1));
        history.record(place("b", 2));
        assert_eq!(history.step(true, Some(place("b", 2))), Some(place("a", 1)));
        assert_eq!(history.forward, vec![place("b", 2)]);
        history.record(place("c", 3));
        assert!(history.forward.is_empty());
    }

    #[test]
    fn travel_to_closed_file_and_back() {
        let (mut app, _events) = with_tab("here.txt", "x\n");
        let here = (
            app.tabs.list[0].buffer().path().to_owned(),
            app.tabs.list[0].cursor(),
        );
        let far = read("far.txt");
        let there = (far.path().to_owned(), Cursor { line: 1, column: 0 });
        app.history.back.push(there.clone());
        app.go_back_or_forward(true);
        app.show(far);
        assert_eq!(app.history.forward, vec![here.clone()]);
        assert!(app.history.back.is_empty());
        app.go_back_or_forward(false);
        assert_eq!(app.tabs.active, 0);
        assert_eq!(app.history.back, vec![there]);
        assert!(app.history.forward.is_empty());
    }

    #[test]
    fn any_opening_forgets_the_unfinished_jump() {
        let (mut app, _events) = with_tab("here.txt", "x\n");
        let far = read("far.txt");
        let path = far.path().to_owned();
        app.go_aside(path.clone(), Some(Cursor { line: 2, column: 0 }), false);
        assert!(app.tabs.panes.aside.is_some() && app.history.jump_target.is_some());
        // Тот же файл открыт из дерева, пока прежний переход ещё читается.
        app.open_file(path.clone());
        assert!(app.tabs.panes.aside.is_none() && app.history.jump_target.is_none());
        app.show(far);
        assert_eq!(app.tabs.list[app.tabs.active].cursor().line, 0);
        assert!(!app.files.browsing());
    }

    #[test]
    fn changed_line_hop_is_a_jump_back_and_forth() {
        let (mut app, _events) = with_tab("hop.txt", "a\nb\nc\nd\n");
        let path = app.tabs.list[0].buffer().path().to_owned();
        app.lang.text_facts_entry(path).changes = std::sync::Arc::new(vec![2]);
        app.jump_to_change(1);
        assert_eq!(app.tabs.list[0].cursor().line, 2);
        app.go_back_or_forward(true);
        assert_eq!(app.tabs.list[0].cursor().line, 0);
        app.go_back_or_forward(false);
        assert_eq!(app.tabs.list[0].cursor().line, 2);
    }

    #[test]
    fn resumed_session_is_not_traced() {
        let (mut app, _events) = headless();
        let (a, b) = (read("one.txt"), read("two.txt"));
        let paths = vec![a.path().to_owned(), b.path().to_owned()];
        app.resume(crate::project::session::Resume {
            dirs: Vec::new(),
            tabs: paths.clone(),
            sides: Vec::new(),
            shown: Some(paths[0].clone()),
            other: None,
            share: None,
            hidden: false,
            encodings: Default::default(),
            wraps: Vec::new(),
            places: Vec::new(),
        });
        app.show(a);
        app.show(b);
        assert_eq!(app.tabs.active, 0);
        assert!(app.history.back.is_empty());
    }

    #[test]
    fn resumed_tabs_keep_the_session_order() {
        let (mut app, _events) = headless();
        let (a, b, c) = (read("first.txt"), read("second.txt"), read("third.txt"));
        let paths = vec![
            a.path().to_owned(),
            b.path().to_owned(),
            c.path().to_owned(),
        ];
        app.resume(crate::project::session::Resume {
            dirs: Vec::new(),
            tabs: paths.clone(),
            sides: Vec::new(),
            shown: Some(paths[1].clone()),
            other: None,
            share: None,
            hidden: false,
            encodings: Default::default(),
            wraps: Vec::new(),
            places: Vec::new(),
        });
        app.show(c);
        app.show(b);
        app.show(a);
        let tabs: Vec<_> = app
            .tabs
            .list
            .iter()
            .map(|tab| tab.buffer().path())
            .collect();
        assert_eq!(tabs, paths);
        assert_eq!(app.tabs.active, 1);
    }
}
