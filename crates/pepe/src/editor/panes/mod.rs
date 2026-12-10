//! Две панели редактора рядом: вкладки левой панели стоят в общем ряду первыми, правой - за
//! ними. Какая панель принимает клавиши, видно по показанной вкладке (`App::active`); у другой
//! панели своя показанная вкладка.

use std::{ops::Range, path::PathBuf};

use pepe_core::Cursor;

use crate::paint;
use crate::{
    app::App,
    editor::{
        layout::layout,
        layout::{other_layout, scale},
    },
};

mod tab_drag;

pub(crate) use tab_drag::{TAB_DRAG_START, TabDrag, TabDragAnimation, TabDrop};

/// Раскладка вкладок по панелям.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Panes {
    /// Вкладок в левой панели; `None` - панель одна.
    pub(crate) cut: Option<usize>,
    /// Показанная вкладка панели, которая не принимает клавиши.
    pub(crate) other: usize,
    /// Доля левой панели в месте под редактор; её меняют, таская границу.
    pub(crate) share: f32,
    /// Верхний видимый ряд вкладок панели, которая не принимает клавиши.
    pub(crate) other_top: usize,
    /// Файл, который откроется в соседней панели, когда прочитается.
    pub(crate) aside: Option<PathBuf>,
}

impl Default for Panes {
    fn default() -> Self {
        Self {
            cut: None,
            other: 0,
            share: 0.5,
            other_top: 0,
            aside: None,
        }
    }
}

/// Доля левой панели, ближе к краю которой граница не встаёт.
pub(crate) const SHARE_MIN: f32 = 0.15;

impl Panes {
    /// Стоит ли вкладка `index` в правой панели.
    pub(crate) fn right(&self, index: usize) -> bool {
        self.cut.is_some_and(|cut| index >= cut)
    }

    /// Вкладки левой (`right` - правой) панели среди `len` вкладок; при одной панели - все.
    pub(crate) fn span(&self, right: bool, len: usize) -> Range<usize> {
        match (self.cut, right) {
            (None, _) => 0..len,
            (Some(cut), false) => 0..cut.min(len),
            (Some(cut), true) => cut.min(len)..len,
        }
    }

    /// Вкладки панели, в которой стоит вкладка `active`.
    pub(crate) fn own(&self, active: usize, len: usize) -> Range<usize> {
        self.span(self.right(active), len)
    }

    /// Показанная вкладка другой панели, если панелей две.
    pub(crate) fn shown_other(&self) -> Option<usize> {
        self.cut.map(|_| self.other)
    }

    /// Показывает вкладку `index`: из другой панели - вместе с переходом клавиш в неё, а прежняя
    /// показанная остаётся показанной в покинутой панели.
    pub(crate) fn focus(&mut self, active: &mut usize, index: usize) {
        if self.cut.is_some() && self.right(index) != self.right(*active) {
            self.other = *active;
        }
        *active = index;
    }

    /// Новая вкладка встала на место `at` в левую (`right` - в правую) панель; до неё вкладок
    /// было `len`. Правая панель у одной появляется, только если есть что оставить слева.
    pub(crate) fn opened(&mut self, active: &mut usize, at: usize, right: bool, len: usize) {
        self.cut = match self.cut {
            None if right && len > 0 => Some(len),
            Some(cut) if !right => Some(cut + 1),
            cut => cut,
        };
        let shift = |index: &mut usize| {
            if *index >= at && len > 0 {
                *index += 1;
            }
        };
        shift(active);
        shift(&mut self.other);
    }

    /// Место новой вкладки в конце панели, соседней с той, где вкладка `active`: при одной
    /// панели - справа, она появится. `true` - вкладка встанет в правую панель.
    pub(crate) fn aside_slot(&self, active: usize, len: usize) -> (usize, bool) {
        match self.cut {
            Some(cut) if self.right(active) => (cut, false),
            _ => (len, true),
        }
    }

    /// Вкладка `index` убрана, вкладок осталось `len`. Показанная вкладка, которую убрали,
    /// уступает место соседке в своей панели; опустевшая панель закрывается.
    pub(crate) fn closed(&mut self, active: &mut usize, index: usize, len: usize) {
        let Some(cut) = self.cut else {
            *active = after_close(*active, index, len);
            return;
        };
        let gone = index >= cut;
        let cut = if gone { cut } else { cut - 1 };
        let fix = |shown: usize| if shown > index { shown - 1 } else { shown };
        if cut == 0 || cut == len {
            // Опустела панель показанной вкладки - показанной становится вкладка другой.
            let kept = match (*active >= cut + usize::from(!gone)) == gone {
                true => self.other,
                false => *active,
            };
            (*active, self.cut) = (fix(kept), None);
            return;
        }
        let pane = if gone { cut..len } else { 0..cut };
        let fix = |shown: usize| match shown == index {
            true => index.clamp(pane.start, pane.end - 1),
            false => fix(shown),
        };
        (*active, self.other) = (fix(*active), fix(self.other));
        self.cut = Some(cut);
    }

    /// Переносит вкладку `index` из ряда `tabs` в другую панель (`to` - в правую или левую;
    /// `None` - в соседнюю): она встаёт в её конец и показывается, клавиши переходят к ней.
    /// При одной панели появляется вторая; панель, из которой ушла последняя вкладка,
    /// закрывается. `false` - переносить некуда.
    pub(crate) fn move_to_other_pane<T>(
        &mut self,
        tabs: &mut Vec<T>,
        active: &mut usize,
        index: usize,
        to: Option<bool>,
    ) -> bool {
        let len = tabs.len();
        let from = self.right(index);
        let right = match (self.cut, to) {
            (_, _) if index >= len => return false,
            (None, _) if len < 2 => return false,
            (None, to) => to.unwrap_or(true),
            (Some(_), Some(to)) if to == from => return false,
            (Some(_), _) => !from,
        };
        // Показанная вкладка панели, из которой уходит вкладка.
        let source = match self.cut.is_none() || self.right(*active) == from {
            true => *active,
            false => self.other,
        };
        let (left, rest): (Vec<usize>, Vec<usize>) = match self.cut {
            // При одной панели остальные вкладки остаются по другую сторону от перенесённой.
            None if right => ((0..len).filter(|&at| at != index).collect(), Vec::new()),
            None => (Vec::new(), (0..len).filter(|&at| at != index).collect()),
            Some(cut) => (
                (0..cut).filter(|&at| at != index).collect(),
                (cut..len).filter(|&at| at != index).collect(),
            ),
        };
        let stay = if right { &left } else { &rest };
        let source = match source == index {
            true => {
                let place = stay.partition_point(|&at| at < index);
                stay.get(place.min(stay.len().saturating_sub(1))).copied()
            }
            false => Some(source),
        };
        let (left_len, order) = match right {
            true => {
                let mut order = left.clone();
                order.extend(rest.iter().copied().chain([index]));
                (left.len(), order)
            }
            false => {
                let mut order = left.clone();
                order.push(index);
                order.extend(rest.iter().copied());
                (left.len() + 1, order)
            }
        };
        let place = |old: usize| order.iter().position(|&at| at == old).unwrap_or(0);
        let mut slots: Vec<Option<T>> = tabs.drain(..).map(Some).collect();
        tabs.extend(order.iter().filter_map(|&at| slots[at].take()));
        self.cut = Some(left_len).filter(|&cut| cut > 0 && cut < len);
        self.other = source.map_or(0, place);
        *active = place(index);

        true
    }

    /// Бросок вкладки `index` в ряд правой (`right`) или левой панели перед вкладкой `slot`
    /// общего ряда (`slot` - конец панели): внутри панели меняется порядок, в другую панель
    /// вкладка переезжает; при одной панели бросок в правую создаёт её. Вкладка показывается,
    /// клавиши переходят к ней. `false` - ничего не изменилось.
    pub(crate) fn drop_tab<T>(
        &mut self,
        tabs: &mut Vec<T>,
        active: &mut usize,
        index: usize,
        right: bool,
        slot: usize,
    ) -> bool {
        if index >= tabs.len() {
            return false;
        }
        // Место вкладки в ряду без неё.
        let place = slot - usize::from(index < slot);
        let moved = match self.cut.is_some() && self.right(index) != right {
            true if self.move_to_other_pane(tabs, active, index, Some(right)) => *active,
            true => return false,
            false if self.cut.is_none() && right => {
                return self.move_to_other_pane(tabs, active, index, Some(true));
            }
            false if place == index => return false,
            false => index,
        };
        let tab = tabs.remove(moved);
        tabs.insert(place, tab);
        let shift = |at: usize| match at == moved {
            true => place,
            false => {
                let at = at - usize::from(at > moved);
                at + usize::from(at >= place)
            }
        };
        (*active, self.other) = (shift(*active), shift(self.other));
        self.focus(active, place);

        true
    }
}

impl App {
    /// Раскладка окна по двум панелям: доля левой, какая раскладывается, что показано в другой.
    pub(crate) fn halve(&mut self) {
        let other = (self.tabs.panes.shown_other()).and_then(|other| self.tabs.list.get(other));
        self.split.halves = other.map(|_| paint::PaneSplit {
            share: self.tabs.panes.share,
            right: self.tabs.panes.right(self.tabs.active),
        });
        self.split.other_viewer = other.is_some_and(|editor| !editor.buffer().is_supported());
        self.split.other_crumbs =
            (self.tabs.panes.shown_other()).is_some_and(|other| self.has_crumbs(other));
        if let Some(halves) = self.split.halves {
            self.painter.side(halves.right);
        }
    }

    /// Клавиши переходят к другой панели редактора; `right` - только к правой или левой.
    pub(crate) fn focus_pane(&mut self, right: Option<bool>) {
        let Some(other) = self.tabs.panes.shown_other() else {
            return;
        };
        if right.is_some_and(|right| right == self.tabs.panes.right(self.tabs.active)) {
            return;
        }
        self.switch_tab(other);
    }

    /// Переносит вкладку `index` в другую панель (`to` - в правую или левую, `None` - в
    /// соседнюю); клавиши переходят к ней.
    pub(crate) fn move_tab_to_other_pane(&mut self, index: usize, to: Option<bool>) {
        self.move_tab(|panes, tabs, active| panes.move_to_other_pane(tabs, active, index, to));
    }

    /// Единственный путь перестановки вкладок между панелями и внутри них: `step` меняет
    /// порядок, панели и показанные; затем призрак остаётся у своей вкладки, сдвиги соседей
    /// обнуляются, клавиши уходят редактору, раскладка панелей и ряды - по новому порядку.
    /// `false` - `step` ничего не изменил.
    fn move_tab(
        &mut self,
        step: impl FnOnce(&mut Panes, &mut Vec<pepe_core::Editor>, &mut usize) -> bool,
    ) -> bool {
        let ghost = (self.tabs.tab_animation.ghost).and_then(|(index, at)| {
            Some((self.tabs.list.get(index)?.buffer().path().to_owned(), at))
        });
        if !step(
            &mut self.tabs.panes,
            &mut self.tabs.list,
            &mut self.tabs.active,
        ) {
            return false;
        }
        self.tabs.tab_animation.shifts.fill((0.0, 0.0));
        self.tabs.tab_animation.ghost =
            ghost.and_then(|(path, at)| Some((self.tabs.index_of(&path)?, at)));
        self.focus(false);
        self.reset_for_shown_file();
        self.arrange();

        true
    }

    /// Показывает файл `path` в соседней панели с курсором на месте `place` (`utf16` - место из
    /// ответа языкового сервера): открытый в той же панели переезжает, ещё не открытый встанет
    /// в соседнюю, когда прочитается.
    pub(crate) fn go_aside(&mut self, path: PathBuf, place: Option<Cursor>, utf16: bool) {
        let how = crate::editor::jump::JumpOptions {
            utf16,
            aside: true,
            skip_history: false,
        };
        self.go_to(path, place, how);
    }

    /// Файл `path` уже открыт во вкладке `index`: если его просили в соседнюю панель, а он в той
    /// же, где клавиши, - вкладка переезжает. Номер вкладки после этого.
    pub(crate) fn aside_open(&mut self, index: usize) -> usize {
        let path = self.tabs.list[index].buffer().path().to_owned();
        let asked = self
            .tabs
            .panes
            .aside
            .take_if(|aside| *aside == path)
            .is_some();
        if asked && self.tabs.panes.right(index) == self.tabs.panes.right(self.tabs.active) {
            self.move_tab_to_other_pane(index, None);
        }

        self.tabs.index_of(&path).unwrap_or(index)
    }

    /// Раскладка вслед за сменой показанной вкладки или панели: колонки, предпросмотр, ряды
    /// вкладок и место под указателем.
    pub(crate) fn arrange(&mut self) {
        self.derive();
        self.point();
        self.update_cursor_icon();
    }

    /// Граница между панелями ведёт к точке `x` окна.
    pub(crate) fn pull_panes(&mut self, x: f64) {
        let Some(window) = self.surface.as_ref().map(|surface| surface.window()) else {
            return;
        };
        let layout = layout(window, self.split);
        let (own, other) = (layout.own, layout.other);
        let gap = paint::pane_gap(&layout).map_or(0, |(_, gap)| gap) as f64;
        let left = own.left.min(other.left) as f64;
        let room = (own.width + other.width) as f64;
        let share = ((x - left - gap / 2.0) / room.max(1.0)) as f32;
        self.tabs.panes.share = share.clamp(SHARE_MIN, 1.0 - SHARE_MIN);
        window.request_redraw();
    }

    /// Ширина левой панели при масштабе 1 для подписи у границы.
    pub(crate) fn left_pane_width(&self) -> Option<usize> {
        let window = self.screen()?;
        let layout = layout(window, self.split);
        let left = match layout.own.left < layout.other.left {
            true => layout.own,
            false => other_layout(window, self.split)?.own,
        };

        Some((left.width as f32 / scale(window, self.split)).round() as usize)
    }
}

/// Показанная вкладка после закрытия вкладки `closed`, когда вкладок осталось `left`:
/// та же, что была, а после закрытия показанной - её правая соседка или последняя.
fn after_close(active: usize, closed: usize, left: usize) -> usize {
    if closed < active || active == left {
        active.saturating_sub(1)
    } else {
        active
    }
}

impl crate::editor::Tabs {
    /// Вкладки прошлого сеанса читаются в произвольном порядке: каждая прочитанная встаёт в
    /// свою панель, показанные остаются показанными.
    pub(crate) fn regroup(&mut self) {
        let Some(cut) = self.order_cut else {
            return;
        };
        let path_of = |index: Option<usize>| {
            index
                .and_then(|index| self.list.get(index))
                .map(|editor| editor.buffer().path().to_owned())
        };
        let shown = path_of(Some(self.active));
        let other = self
            .order_other
            .clone()
            .or_else(|| path_of(self.panes.shown_other()));
        let order = &self.order;
        let left = |editor: &pepe_core::Editor| {
            let rank = order.iter().position(|path| path == editor.buffer().path());
            rank.is_none_or(|rank| rank < cut)
        };
        self.list.sort_by_key(|editor| !left(editor));
        let (len, count) = (
            self.list.len(),
            self.list.iter().filter(|editor| left(editor)).count(),
        );
        self.panes.cut = Some(count).filter(|&count| count > 0 && count < len);
        self.active = shown.and_then(|path| self.index_of(&path)).unwrap_or(0);
        let span = self.panes.span(!self.panes.right(self.active), len);
        self.panes.other = (other.and_then(|path| self.index_of(&path)))
            .filter(|index| span.contains(index))
            .unwrap_or(span.start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Окно без дисплея с вкладками файлов `names` по порядку.
    fn with_tabs(names: &[&str]) -> App {
        let (mut app, _) = crate::app::tests::headless();
        for name in names {
            let dir = crate::infra::util::TempDir::new("panes");
            let path = dir.join(name);
            std::fs::write(&path, name).unwrap();
            let buffer = pepe_core::Buffer::open(&path).unwrap();
            app.tabs.list.push(pepe_core::Editor::new(buffer));
        }

        app
    }

    fn names(app: &App) -> Vec<String> {
        (app.tabs.list.iter())
            .map(|editor| crate::infra::util::name(editor.buffer().path()))
            .collect()
    }

    #[test]
    fn session_tabs_return_to_their_panes_and_carried_tabs_close_their_pane() {
        let mut app = with_tabs(&["c", "a", "b"]);
        let path = |app: &App, index: usize| app.tabs.list[index].buffer().path().to_owned();
        app.tabs.order = vec![path(&app, 1), path(&app, 2), path(&app, 0)];
        // Слева были a и b, справа c; показана a, в правой - c.
        (app.tabs.order_cut, app.tabs.order_other) = (Some(2), Some(path(&app, 0)));
        app.tabs.active = 1;
        app.tabs.regroup();
        assert_eq!(names(&app), ["a", "b", "c"]);
        assert_eq!(
            (app.tabs.panes.cut, app.tabs.active, app.tabs.panes.other),
            (Some(2), 0, 2)
        );
        // Показанная вкладка уходит в правую панель, слева показана соседка.
        app.move_tab_to_other_pane(0, None);
        assert_eq!(names(&app), ["b", "c", "a"]);
        assert_eq!(
            (app.tabs.panes.cut, app.tabs.active, app.tabs.panes.other),
            (Some(1), 2, 0)
        );
        // Ctrl+Tab листает только свою панель.
        app.cycle(1);
        assert_eq!(app.tabs.active, 1);
        // Закрыта последняя вкладка левой панели: панель одна.
        app.remove_tab(0);
        assert_eq!(
            (app.tabs.panes.cut, names(&app)),
            (None, vec!["c".into(), "a".into()])
        );
        assert_eq!(app.tabs.active, 0);
    }

    #[test]
    fn every_tab_move_leaves_the_ghost_with_its_tab_and_the_panes_in_one_state() {
        let state = |app: &App| {
            let ghost = app.tabs.tab_animation.ghost.map(|(index, _)| index);
            let shifted = app
                .tabs
                .tab_animation
                .shifts
                .iter()
                .any(|&shift| shift != (0.0, 0.0));
            let halves = app.split.halves.map(|halves| halves.right);
            (
                names(app),
                app.tabs.panes.clone(),
                app.tabs.active,
                ghost,
                shifted,
                halves,
            )
        };
        // Бросок b на правую половину редактора и перенос b клавишами - одно состояние.
        let mut dropped = with_tabs(&["a", "b", "c"]);
        dropped.activate(1);
        dropped.tabs.drag = Some(TabDrag {
            index: 1,
            from: (0.0, 0.0),
            spot: (0.0, 0.0),
            moving: true,
            target: Some(TabDrop::Split),
        });
        dropped.tabs.tab_animation.ghost = Some((1, (0.0, 0.0)));
        dropped.drop_dragged_tab();
        let mut carried = with_tabs(&["a", "b", "c"]);
        carried.activate(1);
        carried.tabs.tab_animation.ghost = Some((1, (0.0, 0.0)));
        carried.move_tab_to_other_pane(1, Some(true));
        assert_eq!(state(&dropped), state(&carried));
        assert_eq!(names(&carried), ["a", "c", "b"]);
        assert_eq!(
            (carried.tabs.active, carried.split.halves.map(|h| h.right)),
            (2, Some(true))
        );
        // Призрак брошенной b ещё едет, а a уходит в правую панель: призрак остаётся у b.
        let mut app = with_tabs(&["a", "b", "c"]);
        app.tabs.tab_animation.ghost = Some((1, (0.0, 0.0)));
        app.tabs.tab_animation.shifts = vec![(4.0, 0.0); 3];
        app.move_tab_to_other_pane(0, None);
        assert_eq!(names(&app), ["b", "c", "a"]);
        assert_eq!(state(&app).3, Some(0));
        assert!(!state(&app).4);
    }

    #[test]
    fn focusing_a_pane_keeps_every_pane_its_tabs_rows_and_shown_tab() {
        let mut app = with_tabs(&["a", "b", "c", "d", "e", "f"]);
        (app.tabs.panes.cut, app.tabs.panes.other, app.tabs.active) = (Some(3), 5, 1);
        app.halve();
        // Левая панель прокручена на ряд и в ней два ряда, правая - на два ряда и их три.
        (app.tabs.top, app.split.tab_rows) = (1, 2);
        (app.tabs.panes.other_top, app.split.other_rows) = (2, 3);
        // Ряды левой и правой панели: верхний ряд, число рядов, показанная вкладка.
        let sides = |app: &App| {
            let own = (app.tabs.top, app.split.tab_rows, app.tabs.active);
            let other = (
                app.tabs.panes.other_top,
                app.split.other_rows,
                app.tabs.panes.other,
            );
            match app.tabs.panes.right(app.tabs.active) {
                false => (own, other),
                true => (other, own),
            }
        };
        let before = (names(&app), sides(&app));
        for right in [true, false, false, true, true] {
            app.focus_pane(Some(right));
            assert_eq!(app.tabs.panes.right(app.tabs.active), right);
            assert_eq!(app.split.halves.map(|halves| halves.right), Some(right));
            assert_eq!((names(&app), sides(&app)), before);
        }
    }

    fn split(cut: usize, other: usize) -> Panes {
        Panes {
            cut: Some(cut),
            other,
            ..Panes::default()
        }
    }

    #[test]
    fn panes_take_their_spans_of_the_common_row() {
        let panes = split(2, 0);
        assert_eq!(panes.span(false, 5), 0..2);
        assert_eq!(panes.span(true, 5), 2..5);
        assert_eq!(panes.own(3, 5), 2..5);
        assert!(panes.right(2) && !panes.right(1));
        assert_eq!(Panes::default().own(3, 5), 0..5);
        assert_eq!(Panes::default().shown_other(), None);
    }

    #[test]
    fn focus_moves_to_the_pane_of_the_shown_tab_and_the_left_one_keeps_its_tab() {
        let (mut panes, mut active) = (split(2, 3), 1);
        panes.focus(&mut active, 0);
        assert_eq!((active, panes.other), (0, 3));
        panes.focus(&mut active, 4);
        assert_eq!((active, panes.other), (4, 0));
    }

    #[test]
    fn opened_tab_takes_its_pane_and_shifts_the_shown_ones() {
        // Слева две вкладки, справа три; новая встаёт в конец левой.
        let (mut panes, mut active) = (split(2, 0), 3);
        panes.opened(&mut active, 2, false, 5);
        assert_eq!((panes.cut, active, panes.other), (Some(3), 4, 0));
        // При одной панели вкладка в соседнюю встаёт справа, и панелей становится две.
        let (mut panes, mut active) = (Panes::default(), 1);
        assert_eq!(panes.aside_slot(active, 3), (3, true));
        panes.opened(&mut active, 3, true, 3);
        assert_eq!((panes.cut, active), (Some(3), 1));
        // Из правой панели соседняя - левая: вкладка встаёт в её конец.
        assert_eq!(split(2, 0).aside_slot(3, 5), (2, false));
        // Первая вкладка второй панели не делает.
        let (mut panes, mut active) = (Panes::default(), 0);
        panes.opened(&mut active, 0, true, 0);
        assert_eq!((panes.cut, active), (None, 0));
    }

    #[test]
    fn closing_keeps_each_pane_its_shown_tab_and_the_last_tab_closes_the_pane() {
        // Закрыта показанная правой панели: её место занимает правая соседка.
        let (mut panes, mut active) = (split(2, 1), 3);
        panes.closed(&mut active, 3, 4);
        assert_eq!((panes.cut, active, panes.other), (Some(2), 3, 1));
        // Закрыта вкладка левой панели левее её показанной.
        let (mut panes, mut active) = (split(2, 1), 3);
        panes.closed(&mut active, 0, 4);
        assert_eq!((panes.cut, active, panes.other), (Some(1), 2, 0));
        // Закрыта последняя вкладка правой панели с клавишами: остаётся левая с её вкладкой.
        let (mut panes, mut active) = (split(2, 1), 2);
        panes.closed(&mut active, 2, 2);
        assert_eq!((panes.cut, active), (None, 1));
        // Закрыта последняя вкладка левой панели без клавиш: показанная правой остаётся.
        let (mut panes, mut active) = (split(1, 0), 2);
        panes.closed(&mut active, 0, 2);
        assert_eq!((panes.cut, active), (None, 1));
        // Одна панель: закрыта показанная - её место занимает правая соседка, у последней -
        // левая; закрыта другая - показан тот же файл.
        assert_eq!(after_close(1, 1, 3), 1);
        assert_eq!(after_close(3, 3, 3), 2);
        assert_eq!(after_close(2, 0, 3), 1);
        assert_eq!(after_close(1, 3, 3), 1);
        assert_eq!(after_close(0, 0, 0), 0);
    }

    #[test]
    fn dropped_tabs_go_without_a_question_and_the_rest_stay_shown() {
        let mut app = with_tabs(&["a", "b", "c"]);
        let edited = app.tabs.list[1].buffer().path().to_owned();
        app.tabs.list[1].apply(pepe_core::Command::Insert("x".into()));
        app.tabs.active = 2;
        let doomed = [edited.clone(), PathBuf::from("/nowhere")];
        app.drop_tabs(&doomed);
        assert_eq!(names(&app), ["a", "c"]);
        assert_eq!(app.tabs.active, 1);
    }

    #[test]
    fn any_tab_switch_gives_the_keys_to_the_editor() {
        let mut app = with_tabs(&["a", "b"]);
        app.focus(true);
        app.cycle(1);
        assert_eq!((app.tabs.active, app.files.browsing()), (1, false));
        app.focus(true);
        app.mouse.set_hot(paint::Target::Tab(0, false));
        app.tab();
        assert_eq!((app.tabs.active, app.files.browsing()), (0, false));
    }

    #[test]
    fn carried_tab_goes_to_the_end_of_the_other_pane_and_takes_the_keys() {
        // Одна панель: показанная вкладка уходит в новую правую, слева показана соседка.
        let (mut tabs, mut panes, mut active) = (vec!['a', 'b', 'c'], Panes::default(), 1);
        assert!(panes.move_to_other_pane(&mut tabs, &mut active, 1, None));
        assert_eq!(tabs, ['a', 'c', 'b']);
        assert_eq!((panes.cut, active, panes.other), (Some(2), 2, 1));
        // Обратно: правая панель пустеет и закрывается.
        assert!(panes.move_to_other_pane(&mut tabs, &mut active, 2, None));
        assert_eq!(tabs, ['a', 'c', 'b']);
        assert_eq!((panes.cut, active), (None, 2));
        // В новую левую панель.
        let (mut tabs, mut panes, mut active) = (vec!['a', 'b', 'c'], Panes::default(), 0);
        assert!(panes.move_to_other_pane(&mut tabs, &mut active, 2, Some(false)));
        assert_eq!(tabs, ['c', 'a', 'b']);
        assert_eq!((panes.cut, active, panes.other), (Some(1), 0, 1));
        // Вкладка левой панели без клавиш - в правую; правая сохраняет свою показанную.
        let (mut tabs, mut panes, mut active) = (vec!['a', 'b', 'c', 'd'], split(2, 0), 3);
        assert!(panes.move_to_other_pane(&mut tabs, &mut active, 1, None));
        assert_eq!(tabs, ['a', 'c', 'd', 'b']);
        assert_eq!((panes.cut, active, panes.other), (Some(1), 3, 0));
        // В ту же сторону и из одной вкладки переносить некуда.
        assert!(!panes.move_to_other_pane(&mut tabs, &mut active, 3, Some(true)));
        let (mut tabs, mut panes, mut active) = (vec!['a'], Panes::default(), 0);
        assert!(!panes.move_to_other_pane(&mut tabs, &mut active, 0, None));
    }

    #[test]
    fn dropped_tab_takes_its_slot_in_its_own_or_the_other_pane() {
        // Одна панель: вкладка a встаёт за c, показанной остаётся она.
        let (mut tabs, mut panes, mut active) = (vec!['a', 'b', 'c', 'd'], Panes::default(), 0);
        assert!(panes.drop_tab(&mut tabs, &mut active, 0, false, 3));
        assert_eq!(tabs, ['b', 'c', 'a', 'd']);
        assert_eq!((panes.cut, active), (None, 2));
        // Влево, в начало ряда; бросок на своё же место ничего не меняет.
        assert!(panes.drop_tab(&mut tabs, &mut active, 3, false, 0));
        assert_eq!(tabs, ['d', 'b', 'c', 'a']);
        assert_eq!(active, 0);
        assert!(!panes.drop_tab(&mut tabs, &mut active, 1, false, 1));
        assert!(!panes.drop_tab(&mut tabs, &mut active, 1, false, 2));
        // Бросок на правую часть при одной панели: вкладка одна в новой правой.
        assert!(panes.drop_tab(&mut tabs, &mut active, 1, true, 4));
        assert_eq!(tabs, ['d', 'c', 'a', 'b']);
        assert_eq!((panes.cut, active, panes.other), (Some(3), 3, 0));
        // Из левой в правую перед b: правая показывает её, левая - свою d.
        assert!(panes.drop_tab(&mut tabs, &mut active, 1, true, 3));
        assert_eq!(tabs, ['d', 'a', 'c', 'b']);
        assert_eq!((panes.cut, active, panes.other), (Some(2), 2, 0));
        // Порядок внутри правой панели не трогает левую.
        assert!(panes.drop_tab(&mut tabs, &mut active, 3, true, 2));
        assert_eq!(tabs, ['d', 'a', 'b', 'c']);
        assert_eq!((panes.cut, active, panes.other), (Some(2), 2, 0));
        // Из правой в левую на её начало: клавиши уходят в левую, правая показывает c.
        assert!(panes.drop_tab(&mut tabs, &mut active, 2, false, 0));
        assert_eq!(tabs, ['b', 'd', 'a', 'c']);
        assert_eq!((panes.cut, active, panes.other), (Some(3), 0, 3));
        // Последняя вкладка правой в середину левой: правая закрывается.
        assert!(panes.drop_tab(&mut tabs, &mut active, 3, false, 1));
        assert_eq!(tabs, ['b', 'c', 'd', 'a']);
        assert_eq!((panes.cut, active), (None, 1));
    }
}
