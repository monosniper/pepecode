//! Переходы к месту: показ файла с курсором на нужном месте и история переходов.

use crate::app::ask::Never;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use pepe_core::Cursor;

/// Сколько мест помнит история переходов.
const HISTORY: usize = 100;

/// История переходов и место, на которое встанет курсор открываемого файла.
#[derive(Debug, Default)]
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
#[derive(Debug)]
pub(crate) struct JumpTarget {
    pub(crate) path: PathBuf,
    pub(crate) cursor: Cursor,
    pub(crate) utf16: bool,
}

/// Место в файле.
pub(crate) type Place = (PathBuf, Cursor);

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

    /// Место, на которое встанет курсор открываемого файла, забыто.
    pub(crate) fn forget_target(&mut self) {
        self.jump_target = None;
    }

    /// Курсор открываемого файла встанет на `target`.
    pub(crate) fn aim(&mut self, target: Option<JumpTarget>) {
        self.jump_target = target;
    }

    /// Место для показанного файла `shown`, если ради него файл и открывали.
    pub(crate) fn take_target(&mut self, shown: &Path) -> Option<JumpTarget> {
        (self.jump_target).take_if(|landing| landing.path == shown)
    }

    /// Открытие файла `path` не пишется в историю.
    pub(crate) fn skip(&mut self, path: PathBuf) {
        self.skip_history.insert(path);
    }

    /// Открытие файла `path` снова пишется в историю; `true` - его пропускали.
    pub(crate) fn unskip(&mut self, path: &Path) -> bool {
        self.skip_history.remove(path)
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

/// Верх экрана после перехода к строке `row` файла в `rows` строк при экране в `page` строк
/// и верхе `top`; `None` - экран остаётся. С `center` строка встаёт в середину, без него - только
/// если её не видно целиком с запасом в четверть экрана. У начала и конца файла экран не уходит
/// за край: первая строка не ниже верха, последняя не выше низа.
pub(crate) fn landing_top(
    row: usize,
    rows: usize,
    page: usize,
    top: f64,
    center: bool,
) -> Option<f64> {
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
    const PART: crate::app::Part = crate::app::Part::History;
    type Msg = crate::app::Silent<Self>;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {
        msg.never()
    }

    fn on_fact(
        &mut self,
        _: &crate::app::Fact,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    fn next_deadline(&self) -> Option<(std::time::Instant, &'static str)> {
        None
    }

    fn on_deadline(
        &mut self,
        _: std::time::Instant,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
    }

    /// Ждущий открытия файла переход забывается; история остаётся.
    fn reset_after_panic(&mut self) {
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
            app.parts.panes[0].to_owned(),
            crate::app::tests::tab(&app, 0).cursor(),
        );
        let far = read("far.txt");
        let there = (far.path().to_owned(), Cursor { line: 1, column: 0 });
        app.parts.history.back.push(there.clone());
        app.go_back_or_forward(true);
        app.show(far);
        assert_eq!(app.parts.history.forward, vec![here.clone()]);
        assert!(app.parts.history.back.is_empty());
        app.go_back_or_forward(false);
        assert_eq!(app.parts.panes.active, 0);
        assert_eq!(app.parts.history.back, vec![there]);
        assert!(app.parts.history.forward.is_empty());
    }

    #[test]
    fn any_opening_forgets_the_unfinished_jump() {
        let (mut app, _events) = with_tab("here.txt", "x\n");
        let far = read("far.txt");
        let path = far.path().to_owned();
        app.go_aside(path.clone(), Some(Cursor { line: 2, column: 0 }), false);
        assert!(app.parts.panes.sides.aside.is_some() && app.parts.history.jump_target.is_some());
        // Тот же файл открыт из дерева, пока прежний переход ещё читается.
        app.open_file(path.clone());
        assert!(app.parts.panes.sides.aside.is_none() && app.parts.history.jump_target.is_none());
        app.show(far);
        assert_eq!(
            crate::app::tests::tab(&app, app.parts.panes.active)
                .cursor()
                .line,
            0
        );
        assert!(!app.parts.panes.browsing());
    }

    #[test]
    fn changed_line_hop_is_a_jump_back_and_forth() {
        let (mut app, _events) = with_tab("hop.txt", "a\nb\nc\nd\n");
        let path = app.parts.panes[0].to_owned();
        app.parts.lang.changed_lines(path, vec![2]);
        app.jump_to_change(1);
        assert_eq!(crate::app::tests::tab(&app, 0).cursor().line, 2);
        app.go_back_or_forward(true);
        assert_eq!(crate::app::tests::tab(&app, 0).cursor().line, 0);
        app.go_back_or_forward(false);
        assert_eq!(crate::app::tests::tab(&app, 0).cursor().line, 2);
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
        assert_eq!(app.parts.panes.active, 0);
        assert!(app.parts.history.back.is_empty());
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
            .parts
            .panes
            .tabs()
            .iter()
            .map(PathBuf::as_path)
            .collect();
        assert_eq!(tabs, paths);
        assert_eq!(app.parts.panes.active, 1);
    }
}
