//! Раскладка основной области: вкладки в общем ряду (вкладки левой панели - первыми), какая
//! показана и принимает клавиши, панели и их доля, ряды полос вкладок и их прокрутка, протяжка
//! вкладки, раскладка вкладок прошлого сеанса, куда идут клавиши - редактору или дереву.
//! Тексты вкладок - у `Texts`: раскладке полос они приходят аргументом.

use crate::app::ask::Never;
use std::{
    ops::Index,
    path::{Path, PathBuf},
    time::Instant,
};

mod glide;
pub(crate) mod msg;
mod sides;
pub(crate) mod tab_drag;
mod view;

pub(crate) use sides::{SHARE_MIN, Sides};
pub(crate) use tab_drag::{TAB_DRAG_START, TabDrag, TabDragAnimation, TabDrop};

use crate::app::{Fact, Fx};
use crate::editor::tabs::slot;
use crate::editor::texts::msg::TextsMsg;
use msg::{Closing, PanesMsg};

/// Вкладки и панели. Порядок, число и показанную меняют только методы владельца.
#[derive(Debug)]
pub(crate) struct Panes {
    /// Файлы вкладок по порядку; вкладки левой панели - первыми.
    pub(super) tabs: Vec<PathBuf>,
    /// Номер показанной вкладки, которая принимает клавиши.
    pub(super) active: usize,
    /// Две панели редактора: где кончается левая, что показано в другой.
    pub(super) sides: Sides,
    /// Верхний видимый ряд вкладок.
    pub(super) top: usize,
    /// Число рядов вкладок на экране своей панели и другой, по раскладке последнего кадра.
    rows: (usize, usize),
    /// Путь пальцев над вкладками, ещё не набравший на ряд.
    pub(super) pending_swipe: f64,
    /// Вкладки во время протяжки: сдвиги соседей и призрак.
    pub(super) tab_animation: TabDragAnimation,
    /// Нажатая мышью вкладка: её можно протянуть.
    pub(super) drag: Option<TabDrag>,
    /// Вкладка прошлого сеанса, которая станет показанной, когда его вкладки откроются.
    pub(super) resumed: Option<PathBuf>,
    /// Вкладки прошлого сеанса по порядку: прочитанная встаёт на своё место среди них.
    pub(super) order: Vec<PathBuf>,
    /// Сколько первых вкладок `order` - в левой панели; `None` - панель была одна.
    pub(super) order_cut: Option<usize>,
    /// Вкладка, показанная в другой панели прошлого сеанса.
    pub(super) order_other: Option<PathBuf>,
    /// Клавиши у панели файлов, а не у редактора.
    pub(super) browsing: bool,
}

impl Default for Panes {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active: 0,
            sides: Sides::default(),
            top: 0,
            rows: (1, 1),
            pending_swipe: 0.0,
            tab_animation: TabDragAnimation::default(),
            drag: None,
            resumed: None,
            order: Vec::new(),
            order_cut: None,
            order_other: None,
            browsing: false,
        }
    }
}

impl Index<usize> for Panes {
    type Output = Path;

    fn index(&self, index: usize) -> &Path {
        &self.tabs[index]
    }
}

/// Раскладка вкладок прошлого сеанса.
pub(crate) struct SavedTabLayout {
    /// Вкладка, которая станет показанной, когда вкладки откроются.
    pub(crate) shown: Option<PathBuf>,
    /// Сколько первых вкладок - в левой панели; `None` - панель была одна.
    pub(crate) cut: Option<usize>,
    /// Вкладка, показанная в другой панели.
    pub(crate) other: Option<PathBuf>,
    /// Доля левой панели.
    pub(crate) share: Option<f32>,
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

    /// Клавиши переходят к панели файлов (`browsing`) или к редактору; `true` - сменилось.
    pub(crate) fn set_browsing(&mut self, browsing: bool) -> bool {
        std::mem::replace(&mut self.browsing, browsing) != browsing
    }

    /// Вкладки `order` прошлого сеанса откроются по порядку и встанут в раскладку `layout`.
    pub(crate) fn resume(&mut self, order: Vec<PathBuf>, layout: SavedTabLayout) {
        self.resumed = layout.shown;
        self.order_cut = layout.cut;
        self.order_other = layout.other;
        if let Some(share) = layout.share {
            self.sides.share = share.clamp(SHARE_MIN, 1.0 - SHARE_MIN);
        }
        self.order = order;
    }

    /// Файл `path` не открылся: в соседнюю панель его больше не ждут.
    pub(crate) fn forget_aside(&mut self, path: &Path) {
        self.sides.aside.take_if(|aside| aside == path);
    }

    /// Файл `path` просили в соседнюю панель; просьба снята.
    pub(crate) fn take_aside(&mut self, path: &Path) -> bool {
        self.sides.aside.take_if(|aside| aside == path).is_some()
    }

    /// Новая вкладка файла `path`: в соседней панели, если её туда просили, иначе в своей, на
    /// месте из порядка прошлого сеанса. Номер вкладки.
    pub(crate) fn open_tab(&mut self, path: PathBuf) -> usize {
        let len = self.tabs.len();
        let (at, right) = match self.sides.aside.as_deref() == Some(&path) {
            true => {
                self.sides.aside = None;
                self.sides.aside_slot(self.active, len)
            }
            false => {
                let own = self.sides.own(self.active, len);
                let paths = self.tabs[own.clone()].iter().map(PathBuf::as_path);
                let at = own.start + slot(&self.order, paths, &path);

                (at, self.sides.right(self.active))
            }
        };
        self.tabs.insert(at, path);
        self.sides.opened(&mut self.active, at, right, len);

        at
    }

    /// Вкладка, которая была показана в прошлом сеансе, если она уже открыта.
    pub(crate) fn resumed_index(&self) -> Option<usize> {
        self.resumed.as_ref().and_then(|shown| self.index_of(shown))
    }

    /// Файл вкладки `index` переехал в `to`.
    pub(crate) fn retarget(&mut self, index: usize, to: PathBuf) {
        self.tabs[index] = to;
    }

    /// Вкладки прошлого сеанса открыты: его порядок больше не нужен.
    pub(crate) fn forget_resume(&mut self) {
        self.resumed = None;
        self.order.clear();
        (self.order_cut, self.order_other) = (None, None);
    }

    /// Показывает вкладку `index`; `true` - клавиши перешли в другую панель (ряды полос
    /// поменялись местами).
    pub(crate) fn focus_tab(&mut self, index: usize) -> bool {
        let right = self.sides.right(self.active);
        self.sides.focus(&mut self.active, index);
        let crossed = self.sides.cut.is_some() && self.sides.right(self.active) != right;
        if crossed {
            std::mem::swap(&mut self.top, &mut self.sides.other_top);
            self.rows = (self.rows.1, self.rows.0);
        }

        crossed
    }

    /// Вкладка своей панели на `step` дальше по кругу.
    pub(crate) fn cycled(&self, step: isize) -> Option<usize> {
        let own = self.sides.own(self.active, self.tabs.len());
        let count = own.len() as isize;
        let at = (self.active - own.start) as isize + step;

        (count > 0).then(|| own.start + at.rem_euclid(count) as usize)
    }

    /// Убирает вкладку `index`; номер показанной пересчитывается. Файл убранной вкладки.
    pub(crate) fn remove_tab(&mut self, index: usize) -> PathBuf {
        let closed = self.tabs.remove(index);
        let len = self.tabs.len();
        self.sides.closed(&mut self.active, index, len);

        closed
    }

    #[cfg(test)]
    pub(crate) fn push(&mut self, path: PathBuf) {
        self.tabs.push(path);
    }

    #[cfg(test)]
    pub(crate) fn pop(&mut self) -> PathBuf {
        self.tabs.pop().expect("вкладка есть")
    }

    /// Вкладок нет: панель одна, показанная - первая.
    pub(crate) fn reset_panes(&mut self) {
        (self.active, self.sides.cut) = (0, None);
    }

    /// Верхний ряд полосы своей панели - `top`, рядов на экране - `rows`; `true` - верхний ряд
    /// сдвинулся.
    pub(crate) fn set_top(&mut self, top: usize, rows: usize) -> bool {
        self.rows.0 = rows;
        std::mem::replace(&mut self.top, top) != top
    }

    /// Протяжка вкладки.
    pub(crate) fn set_tab_drag(&mut self, drag: Option<TabDrag>) {
        self.drag = drag;
    }

    /// Протяжка вкладки кончилась: какой она была.
    pub(crate) fn take_tab_drag(&mut self) -> Option<TabDrag> {
        self.drag.take()
    }

    /// Путь пальцев по полосе `lines`; столько целых рядов набралось.
    pub(crate) fn swipe(&mut self, lines: f64) -> f64 {
        self.pending_swipe += lines;
        let rows = self.pending_swipe.trunc();
        self.pending_swipe -= rows;

        rows
    }

    /// Пальцы отпущены: путь по полосе забыт.
    pub(crate) fn swipe_end(&mut self) {
        self.pending_swipe = 0.0;
    }

    /// Вкладки прошлого сеанса читаются в произвольном порядке: каждая прочитанная встаёт в
    /// свою панель, показанные остаются показанными.
    pub(crate) fn regroup(&mut self) {
        let Some(cut) = self.order_cut else {
            return;
        };
        let shown = self.shown().map(Path::to_owned);
        let other = (self.order_other.clone()).or_else(|| self.shown_other().map(Path::to_owned));
        let order = &self.order;
        let left = |path: &PathBuf| {
            let rank = order.iter().position(|known| known == path);
            rank.is_none_or(|rank| rank < cut)
        };
        self.tabs.sort_by_key(|path| !left(path));
        let (len, count) = (
            self.tabs.len(),
            self.tabs.iter().filter(|path| left(path)).count(),
        );
        self.sides.cut = Some(count).filter(|&count| count > 0 && count < len);
        self.active = shown.and_then(|path| self.index_of(&path)).unwrap_or(0);
        let span = self.sides.span(!self.sides.right(self.active), len);
        self.sides.other = (other.and_then(|path| self.index_of(&path)))
            .filter(|index| span.contains(index))
            .unwrap_or(span.start);
    }
}

impl Panes {
    /// Файлы закрываемых вкладок по порядку, показанные - последними.
    fn closing(&self, closing: Closing) -> Vec<PathBuf> {
        let len = self.tabs.len();
        let picked: Vec<usize> = match closing {
            Closing::Active => (self.active < len)
                .then_some(self.active)
                .into_iter()
                .collect(),
            Closing::Tab(path) => self.index_of(&path).into_iter().collect(),
            Closing::Pane => self.sides.own(self.active, len).collect(),
            Closing::Menu { path, action } => match self.index_of(&path) {
                Some(index) => (self.sides.own(index, len))
                    .filter(|&other| action.closes(index, other))
                    .collect(),
                None => Vec::new(),
            },
        };
        let shown = [Some(self.active), self.sides.shown_other()];
        let (last, first): (Vec<usize>, Vec<usize>) =
            (picked.into_iter()).partition(|index| shown.contains(&Some(*index)));

        (first.into_iter().chain(last))
            .map(|index| self.tabs[index].clone())
            .collect()
    }

    /// Текст `path` закрыт: его вкладка убрана; была показана - показана соседняя.
    fn closed(&mut self, path: &Path, fx: &mut Fx<Self>) {
        let Some(index) = self.index_of(path) else {
            return;
        };
        let shown = |panes: &Panes| {
            let path = |path: Option<&Path>| path.map(Path::to_owned);
            (path(panes.shown()), path(panes.shown_other()))
        };
        let before = shown(self);
        self.remove_tab(index);
        if shown(self) != before {
            // мост: Т2а
            fx.legacy("показ", |app| app.reset_for_shown_file());
        }
        fx.redraw();
    }
}

impl crate::app::Component for Panes {
    const PART: crate::app::Part = crate::app::Part::Panes;
    type Msg = PanesMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, fx: &mut Fx<Self>) {
        match msg {
            PanesMsg::Close(closing) => {
                let paths = self.closing(closing);
                if !paths.is_empty() {
                    fx.to(TextsMsg::Close { paths });
                }
            }
        }
    }

    fn on_fact(&mut self, fact: &Fact, _: &mut crate::app::Cx, fx: &mut Fx<Self>) {
        if let Fact::Closed { path, .. } = fact {
            self.closed(path, fx);
        }
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: Instant, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {}

    /// Протяжка вкладки снята; вкладки и панели остаются.
    fn reset_after_panic(&mut self) {
        self.drag = None;
        self.tab_animation = TabDragAnimation::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::paint;

    #[test]
    fn reset_after_panic_on_close_keeps_the_tabs_and_their_texts() {
        use crate::app::harness::{Harness, Part, Scene, Step, scenario};
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Panes, Step::Msg("Close"));
            h.key("Ctrl+W");
        };
        let h = scenario!(
            Panes,
            scene: |s: Scene| s.project(&[("a.txt", "а"), ("b.txt", "б")]).open("a.txt").open("b.txt"),
            steps: fall,
        );
        assert_eq!(h.view::<Panes>().len(), 2);
        assert_eq!(h.view::<crate::editor::Texts>().iter().count(), 2);
        h.copies_agree();
    }

    /// Окно без дисплея с вкладками файлов `names` по порядку.
    fn with_tabs(names: &[&str]) -> App {
        let (mut app, _) = crate::app::tests::headless();
        for name in names {
            let dir = crate::infra::util::TempDir::new("panes");
            let path = dir.join(name);
            std::fs::write(&path, name).unwrap();
            let buffer = pepe_core::Buffer::open(&path).unwrap();
            crate::app::tests::add_tab(&mut app, pepe_core::Editor::new(buffer));
        }

        app
    }

    fn names(app: &App) -> Vec<String> {
        (app.parts.panes.tabs.iter())
            .map(|path| crate::infra::util::name(path))
            .collect()
    }

    #[test]
    fn session_tabs_return_to_their_panes_and_carried_tabs_close_their_pane() {
        let mut app = with_tabs(&["c", "a", "b"]);
        let path = |app: &App, index: usize| app.parts.panes.tabs[index].clone();
        app.parts.panes.order = vec![path(&app, 1), path(&app, 2), path(&app, 0)];
        // Слева были a и b, справа c; показана a, в правой - c.
        (app.parts.panes.order_cut, app.parts.panes.order_other) = (Some(2), Some(path(&app, 0)));
        app.parts.panes.active = 1;
        app.parts.panes.regroup();
        assert_eq!(names(&app), ["a", "b", "c"]);
        assert_eq!(
            (
                app.parts.panes.sides.cut,
                app.parts.panes.active,
                app.parts.panes.sides.other
            ),
            (Some(2), 0, 2)
        );
        // Показанная вкладка уходит в правую панель, слева показана соседка.
        app.move_tab_to_other_pane(0, None);
        assert_eq!(names(&app), ["b", "c", "a"]);
        assert_eq!(
            (
                app.parts.panes.sides.cut,
                app.parts.panes.active,
                app.parts.panes.sides.other
            ),
            (Some(1), 2, 0)
        );
        // Ctrl+Tab листает только свою панель.
        app.cycle(1);
        assert_eq!(app.parts.panes.active, 1);
        // Закрыта последняя вкладка левой панели: панель одна.
        app.send(TextsMsg::Drop(vec![path(&app, 0)]));
        assert_eq!(
            (app.parts.panes.sides.cut, names(&app)),
            (None, vec!["c".into(), "a".into()])
        );
        assert_eq!(app.parts.panes.active, 0);
    }

    #[test]
    fn every_tab_move_leaves_the_ghost_with_its_tab_and_the_panes_in_one_state() {
        let state = |app: &App| {
            let ghost = app.parts.panes.tab_animation.ghost.map(|(index, _)| index);
            let shifted = app
                .parts
                .panes
                .tab_animation
                .shifts
                .iter()
                .any(|&shift| shift != (0.0, 0.0));
            let halves = crate::frame::derive::halves(&app.parts).map(|halves| halves.right);
            (
                names(app),
                app.parts.panes.sides.clone(),
                app.parts.panes.active,
                ghost,
                shifted,
                halves,
            )
        };
        // Бросок b на правую половину редактора и перенос b клавишами - одно состояние.
        let mut dropped = with_tabs(&["a", "b", "c"]);
        dropped.activate(1);
        dropped.parts.panes.drag = Some(TabDrag {
            index: 1,
            from: (0.0, 0.0),
            spot: (0.0, 0.0),
            moving: true,
            target: Some(TabDrop::Split),
        });
        dropped.parts.panes.tab_animation.ghost = Some((1, (0.0, 0.0)));
        dropped.drop_dragged_tab();
        let mut carried = with_tabs(&["a", "b", "c"]);
        carried.activate(1);
        carried.parts.panes.tab_animation.ghost = Some((1, (0.0, 0.0)));
        carried.move_tab_to_other_pane(1, Some(true));
        assert_eq!(state(&dropped), state(&carried));
        assert_eq!(names(&carried), ["a", "c", "b"]);
        assert_eq!(
            (
                carried.parts.panes.active,
                crate::frame::derive::halves(&carried.parts).map(|h| h.right)
            ),
            (2, Some(true))
        );
        // Призрак брошенной b ещё едет, а a уходит в правую панель: призрак остаётся у b.
        let mut app = with_tabs(&["a", "b", "c"]);
        app.parts.panes.tab_animation.ghost = Some((1, (0.0, 0.0)));
        app.parts.panes.tab_animation.shifts = vec![(4.0, 0.0); 3];
        app.move_tab_to_other_pane(0, None);
        assert_eq!(names(&app), ["b", "c", "a"]);
        assert_eq!(state(&app).3, Some(0));
        assert!(!state(&app).4);
    }

    #[test]
    fn focusing_a_pane_keeps_every_pane_its_tabs_rows_and_shown_tab() {
        let mut app = with_tabs(&["a", "b", "c", "d", "e", "f"]);
        (
            app.parts.panes.sides.cut,
            app.parts.panes.sides.other,
            app.parts.panes.active,
        ) = (Some(3), 5, 1);
        // Левая панель прокручена на ряд и в ней два ряда, правая - на два ряда и их три.
        (app.parts.panes.top, app.parts.panes.sides.other_top) = (1, 2);
        app.parts.panes.rows = (2, 3);
        // Ряды левой и правой панели: верхний ряд, число рядов, показанная вкладка.
        let sides = |app: &App| {
            let rows = app.parts.panes.rows;
            let own = (app.parts.panes.top, rows.0, app.parts.panes.active);
            let other = (
                app.parts.panes.sides.other_top,
                rows.1,
                app.parts.panes.sides.other,
            );
            match app.parts.panes.sides.right(app.parts.panes.active) {
                false => (own, other),
                true => (other, own),
            }
        };
        let before = (names(&app), sides(&app));
        for right in [true, false, false, true, true] {
            app.focus_pane(Some(right));
            assert_eq!(app.parts.panes.sides.right(app.parts.panes.active), right);
            let halves = crate::frame::derive::halves(&app.parts);
            assert_eq!(halves.map(|halves| halves.right), Some(right));
            assert_eq!((names(&app), sides(&app)), before);
        }
    }

    #[test]
    fn dropped_tabs_go_without_a_question_and_the_rest_stay_shown() {
        let mut app = with_tabs(&["a", "b", "c"]);
        let edited = app.parts.panes.tabs[1].clone();
        app.parts.texts[&edited].apply(pepe_core::Command::Insert("x".into()));
        app.parts.panes.active = 2;
        let doomed = [edited.clone(), PathBuf::from("/nowhere")];
        app.send(TextsMsg::Drop(doomed.to_vec()));
        assert_eq!(names(&app), ["a", "c"]);
        assert_eq!(app.parts.panes.active, 1);
    }

    #[test]
    fn any_tab_switch_gives_the_keys_to_the_editor() {
        let mut app = with_tabs(&["a", "b"]);
        app.focus(true);
        app.cycle(1);
        assert_eq!(
            (app.parts.panes.active, app.parts.panes.browsing()),
            (1, false)
        );
        app.focus(true);
        app.parts.mouse.set_hot(paint::Target::Tab(0, false));
        app.tab();
        assert_eq!(
            (app.parts.panes.active, app.parts.panes.browsing()),
            (0, false)
        );
    }
}
