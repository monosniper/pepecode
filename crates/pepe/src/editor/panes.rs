//! Две панели редактора рядом: вкладки левой панели стоят в общем ряду первыми, правой - за
//! ними. Какая панель принимает клавиши, видно по показанной вкладке (`App::active`); у другой
//! панели своя показанная вкладка.

use std::{
    ops::Range,
    path::PathBuf,
    time::{Duration, Instant},
};

use pepe_core::Cursor;

use crate::paint;
use crate::{
    app::App,
    editor::{
        layout::layout,
        layout::{other_layout, scale},
    },
};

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
    pub(crate) fn carry<T>(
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
            true if self.carry(tabs, active, index, Some(right)) => *active,
            true => return false,
            false if self.cut.is_none() && right => {
                return self.carry(tabs, active, index, Some(true));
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

/// Куда бросят вкладку, которую тянут мышью.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TabDrop {
    /// В ряд правой (`right`) или левой панели перед вкладкой `slot` общего ряда.
    Row { right: bool, slot: usize },
    /// На правую часть редактора при одной панели: вкладка встанет в новую правую.
    Split,
}

/// Вкладка, нажатая мышью: её можно протянуть в другое место.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TabDrag {
    /// Номер вкладки в общем ряду и точка окна, где её нажали.
    pub(crate) index: usize,
    pub(crate) from: (f64, f64),
    /// Левый верх вкладки в окне при нажатии: призрак идёт от него за указателем.
    pub(crate) spot: (f32, f32),
    /// Указатель ушёл от точки нажатия дальше порога: идёт протяжка.
    pub(crate) moving: bool,
    pub(crate) target: Option<TabDrop>,
}

/// Полоса вкладок панели: место в окне, правая ли, вкладки панели в общем ряду, верхний
/// видимый ряд.
type Strip = (paint::Area, bool, Range<usize>, usize);

/// Вкладки во время протяжки и после неё.
#[derive(Default)]
pub(crate) struct TabGlide {
    /// Сдвиг каждой вкладки общего ряда по горизонтали и вертикали, в пикселях.
    pub(crate) shifts: Vec<(f32, f32)>,
    /// Призрак протягиваемой вкладки: её номер и левый верх в окне. После броска или отмены
    /// он доезжает до места вкладки, вкладка до того не рисуется.
    pub(crate) ghost: Option<(usize, (f32, f32))>,
    /// Время прошлого шага.
    at: Option<Instant>,
}

/// Время, за которое сдвиг проходит примерно две трети пути до цели.
const GLIDE: f32 = 0.06;
/// Наибольший учитываемый шаг между кадрами.
const GLIDE_STEP: Duration = Duration::from_millis(33);

/// Шаг `value` к `target` за время `step`; `true` - дошёл.
fn ease(value: &mut f32, target: f32, step: f32) -> bool {
    *value += (target - *value) * (1.0 - (-step / GLIDE).exp());
    let done = (target - *value).abs() < 0.5;
    if done {
        *value = target;
    }

    done
}

/// Путь указателя при масштабе 1, после которого нажатая вкладка начинает тянуться.
pub(crate) const TAB_DRAG_START: f64 = 5.0;

impl App {
    /// Раскладка окна по двум панелям: доля левой, какая раскладывается, что показано в другой.
    pub(crate) fn halve(&mut self) {
        let other = (self.panes.shown_other()).and_then(|other| self.tabs.get(other));
        self.split.halves = other.map(|_| paint::Halves {
            share: self.panes.share,
            right: self.panes.right(self.active),
        });
        self.split.other_viewer = other.is_some_and(|editor| !editor.buffer().is_supported());
        if let Some(halves) = self.split.halves {
            self.painter.side(halves.right);
        }
    }

    /// Клавиши переходят к другой панели редактора; `right` - только к правой или левой.
    pub(crate) fn focus_pane(&mut self, right: Option<bool>) {
        let Some(other) = self.panes.shown_other() else {
            return;
        };
        if right.is_some_and(|right| right == self.panes.right(self.active)) {
            return;
        }
        self.switch_tab(other);
    }

    /// Переносит вкладку `index` в другую панель (`to` - в правую или левую, `None` - в
    /// соседнюю); клавиши переходят к ней.
    pub(crate) fn carry(&mut self, index: usize, to: Option<bool>) {
        self.move_tab(|panes, tabs, active| panes.carry(tabs, active, index, to));
    }

    /// Единственный путь перестановки вкладок между панелями и внутри них: `step` меняет
    /// порядок, панели и показанные; затем призрак остаётся у своей вкладки, сдвиги соседей
    /// обнуляются, клавиши уходят редактору, раскладка панелей и ряды - по новому порядку.
    /// `false` - `step` ничего не изменил.
    fn move_tab(
        &mut self,
        step: impl FnOnce(&mut Panes, &mut Vec<pepe_core::Editor>, &mut usize) -> bool,
    ) -> bool {
        let ghost = (self.tab_glide.ghost)
            .and_then(|(index, at)| Some((self.tabs.get(index)?.buffer().path().to_owned(), at)));
        if !step(&mut self.panes, &mut self.tabs, &mut self.active) {
            return false;
        }
        self.tab_glide.shifts.fill((0.0, 0.0));
        self.tab_glide.ghost = ghost.and_then(|(path, at)| Some((self.tab_of(&path)?, at)));
        self.focus(false);
        self.settle();
        self.arrange();

        true
    }

    /// Нажатая вкладка идёт за указателем: дальше порога начинается протяжка, цель броска
    /// следует за указателем.
    pub(crate) fn pull_tab(&mut self) {
        let Some(mut drag) = self.mouse.tab_drag else {
            return;
        };
        let Some(window) = self.surface.as_ref().map(|surface| surface.window()) else {
            return;
        };
        let at = self.mouse.window;
        let far = f64::from(scale(window, self.split)) * TAB_DRAG_START;
        drag.moving |= (at.x - drag.from.0).hypot(at.y - drag.from.1) > far;
        if !drag.moving {
            return;
        }
        let target = self.tab_target(drag.index);
        let changed = !self
            .mouse
            .tab_drag
            .is_some_and(|old| old.moving && old.target == target);
        drag.target = target;
        self.mouse.tab_drag = Some(drag);
        if changed {
            self.aim();
        }
        // Призрак вкладки идёт за указателем.
        self.redraw();
    }

    /// Куда встанет вкладка `index`, если бросить её под указателем.
    fn tab_target(&mut self, index: usize) -> Option<TabDrop> {
        let len = self.tabs.len();
        if let Some((right, slot)) = self.tab_slot(index).filter(|_| len > 0) {
            return Some(TabDrop::Row { right, slot });
        }
        let window = self.surface.as_ref()?.window();
        let (x, y) = (self.mouse.window.x, self.mouse.window.y);
        let inside = |area: paint::Area| {
            (area.left as f64..(area.left + area.width) as f64).contains(&x)
                && (area.top as f64..(area.top + area.height) as f64).contains(&y)
        };
        let sheet = layout(window, self.split).sheet;
        let half = sheet.left as f64 + sheet.width as f64 / 2.0;
        (self.panes.cut.is_none() && len > 1 && index < len && inside(sheet) && x >= half)
            .then_some(TabDrop::Split)
    }

    /// Полосы вкладок панелей: своя и другой, если панелей две.
    fn strips(&self) -> Vec<Strip> {
        let Some(window) = self.surface.as_ref().map(|surface| surface.window()) else {
            return Vec::new();
        };
        let (len, right) = (self.tabs.len(), self.panes.right(self.active));
        let own = (
            layout(window, self.split).tabs,
            right,
            self.panes.span(right, len),
            self.tab_top,
        );
        let other = other_layout(window, self.split).map(|other| {
            (
                other.tabs,
                !right,
                self.panes.span(!right, len),
                self.panes.other_top,
            )
        });

        std::iter::once(own).chain(other).collect()
    }

    /// Ряд вкладок под указателем для протягиваемой вкладки `dragged`: панель (`true` - правая),
    /// место броска в общем ряду.
    fn tab_slot(&mut self, dragged: usize) -> Option<(bool, usize)> {
        let window = self.surface.as_ref()?.window();
        let scale = scale(window, self.split);
        let (x, y) = (self.mouse.window.x, self.mouse.window.y);
        let (area, right, span, top) = self.strips().into_iter().find(|(area, ..)| {
            let (left, top) = (area.left as f64, area.top as f64);
            (left..left + area.width as f64).contains(&x)
                && (top..top + area.height as f64).contains(&y)
        })?;
        let point = (x - area.left as f64, y - area.top as f64);
        let inside = span.contains(&dragged).then(|| dragged - span.start);
        let tabs = &self.tabs[span.clone()];
        let room = (area.width, top);
        let slot = (self.painter).tab_slot(point, scale, tabs, room, inside);

        Some((right, span.start + slot))
    }

    /// Шаг сдвигов вкладок и призрака к их цели в кадре; `true` - ещё едут.
    pub(crate) fn glide_tabs(&mut self, now: Instant) -> bool {
        let len = self.tabs.len();
        let glide = &mut self.tab_glide;
        glide.shifts.resize(len, (0.0, 0.0));
        let drag = (self.mouse.tab_drag).filter(|drag| drag.moving && drag.index < len);
        glide.ghost = glide.ghost.filter(|(index, _)| *index < len);
        if drag.is_none() && glide.ghost.is_none() && glide.shifts.iter().all(|&s| s == (0.0, 0.0))
        {
            glide.at = None;
            return false;
        }
        let step = glide.at.map_or(GLIDE_STEP, |at| (now - at).min(GLIDE_STEP));
        glide.at = Some(now);
        let Some(window) = self.surface.as_ref().map(|surface| surface.window()) else {
            return false;
        };
        let scale = scale(window, self.split);
        // Место каждой вкладки в окне без сдвигов и цель сдвигов.
        let mut spots = vec![(0.0, 0.0); len];
        let mut targets = vec![(0.0, 0.0); len];
        let dragged = drag.map(|drag| drag.index);
        let mut placed_all = Vec::new();
        for (area, right, span, top) in self.strips() {
            let tabs = &self.tabs[span.clone()];
            let placed = (self.painter).tab_places(scale, tabs, area.width);
            for (index, &(row, left, _)) in placed.iter().enumerate() {
                let above = paint::tab_row_top(row.saturating_sub(top), scale);
                spots[span.start + index] = (area.left as f32 + left, (area.top + above) as f32);
            }
            placed_all.push((right, span, placed, area.width));
        }
        let room = dragged.and_then(|dragged| {
            (placed_all.iter())
                .find(|(_, span, ..)| span.contains(&dragged))
                .map(|(_, span, placed, ..)| {
                    let (_, left, right) = placed[dragged - span.start];
                    right - left
                })
        });
        if let (Some(drag), Some(room)) = (drag, room) {
            for (right, span, _, width) in placed_all {
                let inside = span.contains(&drag.index).then(|| drag.index - span.start);
                let gap = match drag.target {
                    Some(TabDrop::Row { right: to, slot }) if to == right => {
                        Some((slot - span.start, room))
                    }
                    _ => None,
                };
                let tabs = &self.tabs[span.clone()];
                let shifts = (self.painter).tab_spread(scale, tabs, width, inside, gap);
                targets[span].copy_from_slice(&shifts);
            }
        }
        let glide = &mut self.tab_glide;
        let step = step.as_secs_f32();
        let mut done = true;
        for (shift, target) in glide.shifts.iter_mut().zip(targets) {
            done &= ease(&mut shift.0, target.0, step) & ease(&mut shift.1, target.1, step);
        }
        glide.ghost = match (drag, glide.ghost) {
            (Some(drag), _) => {
                let (left, top) = drag.spot;
                let at = self.mouse.window;
                let moved = ((at.x - drag.from.0) as f32, (at.y - drag.from.1) as f32);
                Some((drag.index, (left + moved.0, top + moved.1)))
            }
            (None, Some((index, (mut x, mut y)))) => {
                let (left, top) = spots[index];
                let arrived = ease(&mut x, left, step) & ease(&mut y, top, step);
                done &= arrived;
                (!arrived).then_some((index, (x, y)))
            }
            (None, None) => None,
        };

        !done
    }

    /// Отпускание кнопки бросает протянутую вкладку в цель.
    pub(crate) fn drop_dragged_tab(&mut self) {
        let Some(drag) = self.mouse.tab_drag.take() else {
            return;
        };
        if !drag.moving {
            return;
        }
        let (right, slot) = match drag.target {
            Some(TabDrop::Row { right, slot, .. }) => (right, slot),
            Some(TabDrop::Split) => (true, self.tabs.len()),
            None => (false, drag.index),
        };
        let moved = drag.target.is_some()
            && self.move_tab(|panes, tabs, active| {
                panes.drop_tab(tabs, active, drag.index, right, slot)
            });
        if !moved {
            self.arrange();
        }
        self.redraw();
    }

    /// Протяжка вкладки отменяется: вкладка остаётся на месте, призрак и соседи доезжают туда же.
    pub(crate) fn cancel_tab_drag(&mut self) {
        if self.mouse.tab_drag.take().is_some_and(|drag| drag.moving) {
            self.arrange();
            self.redraw();
        }
    }

    /// Показывает файл `path` в соседней панели с курсором на месте `place` (`utf16` - место из
    /// ответа языкового сервера): открытый в той же панели переезжает, ещё не открытый встанет
    /// в соседнюю, когда прочитается.
    pub(crate) fn go_aside(&mut self, path: PathBuf, place: Option<Cursor>, utf16: bool) {
        let how = crate::editor::jump::How {
            utf16,
            aside: true,
            untraced: false,
        };
        self.go_to(path, place, how);
    }

    /// Файл `path` уже открыт во вкладке `index`: если его просили в соседнюю панель, а он в той
    /// же, где клавиши, - вкладка переезжает. Номер вкладки после этого.
    pub(crate) fn aside_open(&mut self, index: usize) -> usize {
        let path = self.tabs[index].buffer().path().to_owned();
        let asked = self.panes.aside.take_if(|aside| *aside == path).is_some();
        if asked && self.panes.right(index) == self.panes.right(self.active) {
            self.carry(index, None);
        }

        self.tab_of(&path).unwrap_or(index)
    }

    /// Раскладка вслед за сменой показанной вкладки или панели: колонки, предпросмотр, ряды
    /// вкладок и место под указателем.
    pub(crate) fn arrange(&mut self) {
        self.derive();
        self.point();
        self.aim();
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
        self.panes.share = share.clamp(SHARE_MIN, 1.0 - SHARE_MIN);
        window.request_redraw();
    }

    /// Вкладки прошлого сеанса читаются в произвольном порядке: каждая прочитанная встаёт в
    /// свою панель, показанные остаются показанными.
    pub(crate) fn regroup(&mut self) {
        let Some(cut) = self.session.cut else {
            return;
        };
        let path_of = |index: Option<usize>| {
            index
                .and_then(|index| self.tabs.get(index))
                .map(|editor| editor.buffer().path().to_owned())
        };
        let shown = path_of(Some(self.active));
        let other = self
            .session
            .other
            .clone()
            .or_else(|| path_of(self.panes.shown_other()));
        let order = &self.session.order;
        let left = |editor: &pepe_core::Editor| {
            let rank = order.iter().position(|path| path == editor.buffer().path());
            rank.is_none_or(|rank| rank < cut)
        };
        self.tabs.sort_by_key(|editor| !left(editor));
        let (len, count) = (
            self.tabs.len(),
            self.tabs.iter().filter(|editor| left(editor)).count(),
        );
        self.panes.cut = Some(count).filter(|&count| count > 0 && count < len);
        self.active = shown.and_then(|path| self.tab_of(&path)).unwrap_or(0);
        let span = self.panes.span(!self.panes.right(self.active), len);
        self.panes.other = (other.and_then(|path| self.tab_of(&path)))
            .filter(|index| span.contains(index))
            .unwrap_or(span.start);
    }

    /// Ширина левой панели при масштабе 1 для подписи у границы.
    pub(crate) fn left_pane_width(&self) -> Option<usize> {
        let window = self.surface.as_ref()?.window();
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
            app.tabs.push(pepe_core::Editor::new(buffer));
        }

        app
    }

    fn names(app: &App) -> Vec<String> {
        (app.tabs.iter())
            .map(|editor| crate::infra::util::name(editor.buffer().path()))
            .collect()
    }

    #[test]
    fn session_tabs_return_to_their_panes_and_carried_tabs_close_their_pane() {
        let mut app = with_tabs(&["c", "a", "b"]);
        let path = |app: &App, index: usize| app.tabs[index].buffer().path().to_owned();
        app.session.order = vec![path(&app, 1), path(&app, 2), path(&app, 0)];
        // Слева были a и b, справа c; показана a, в правой - c.
        (app.session.cut, app.session.other) = (Some(2), Some(path(&app, 0)));
        app.active = 1;
        app.regroup();
        assert_eq!(names(&app), ["a", "b", "c"]);
        assert_eq!(
            (app.panes.cut, app.active, app.panes.other),
            (Some(2), 0, 2)
        );
        // Показанная вкладка уходит в правую панель, слева показана соседка.
        app.carry(0, None);
        assert_eq!(names(&app), ["b", "c", "a"]);
        assert_eq!(
            (app.panes.cut, app.active, app.panes.other),
            (Some(1), 2, 0)
        );
        // Ctrl+Tab листает только свою панель.
        app.cycle(1);
        assert_eq!(app.active, 1);
        // Закрыта последняя вкладка левой панели: панель одна.
        app.remove_tab(0);
        assert_eq!(
            (app.panes.cut, names(&app)),
            (None, vec!["c".into(), "a".into()])
        );
        assert_eq!(app.active, 0);
    }

    #[test]
    fn every_tab_move_leaves_the_ghost_with_its_tab_and_the_panes_in_one_state() {
        let state = |app: &App| {
            let ghost = app.tab_glide.ghost.map(|(index, _)| index);
            let shifted = app
                .tab_glide
                .shifts
                .iter()
                .any(|&shift| shift != (0.0, 0.0));
            let halves = app.split.halves.map(|halves| halves.right);
            (
                names(app),
                app.panes.clone(),
                app.active,
                ghost,
                shifted,
                halves,
            )
        };
        // Бросок b на правую половину редактора и перенос b клавишами - одно состояние.
        let mut dropped = with_tabs(&["a", "b", "c"]);
        dropped.activate(1);
        dropped.mouse.tab_drag = Some(TabDrag {
            index: 1,
            from: (0.0, 0.0),
            spot: (0.0, 0.0),
            moving: true,
            target: Some(TabDrop::Split),
        });
        dropped.tab_glide.ghost = Some((1, (0.0, 0.0)));
        dropped.drop_dragged_tab();
        let mut carried = with_tabs(&["a", "b", "c"]);
        carried.activate(1);
        carried.tab_glide.ghost = Some((1, (0.0, 0.0)));
        carried.carry(1, Some(true));
        assert_eq!(state(&dropped), state(&carried));
        assert_eq!(names(&carried), ["a", "c", "b"]);
        assert_eq!(
            (carried.active, carried.split.halves.map(|h| h.right)),
            (2, Some(true))
        );
        // Призрак брошенной b ещё едет, а a уходит в правую панель: призрак остаётся у b.
        let mut app = with_tabs(&["a", "b", "c"]);
        app.tab_glide.ghost = Some((1, (0.0, 0.0)));
        app.tab_glide.shifts = vec![(4.0, 0.0); 3];
        app.carry(0, None);
        assert_eq!(names(&app), ["b", "c", "a"]);
        assert_eq!(state(&app).3, Some(0));
        assert!(!state(&app).4);
    }

    #[test]
    fn focusing_a_pane_keeps_every_pane_its_tabs_rows_and_shown_tab() {
        let mut app = with_tabs(&["a", "b", "c", "d", "e", "f"]);
        (app.panes.cut, app.panes.other, app.active) = (Some(3), 5, 1);
        app.halve();
        // Левая панель прокручена на ряд и в ней два ряда, правая - на два ряда и их три.
        (app.tab_top, app.split.tab_rows) = (1, 2);
        (app.panes.other_top, app.split.other_rows) = (2, 3);
        // Ряды левой и правой панели: верхний ряд, число рядов, показанная вкладка.
        let sides = |app: &App| {
            let own = (app.tab_top, app.split.tab_rows, app.active);
            let other = (app.panes.other_top, app.split.other_rows, app.panes.other);
            match app.panes.right(app.active) {
                false => (own, other),
                true => (other, own),
            }
        };
        let before = (names(&app), sides(&app));
        for right in [true, false, false, true, true] {
            app.focus_pane(Some(right));
            assert_eq!(app.panes.right(app.active), right);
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
        let edited = app.tabs[1].buffer().path().to_owned();
        app.tabs[1].apply(pepe_core::Command::Insert("x".into()));
        app.active = 2;
        let doomed = [edited.clone(), PathBuf::from("/nowhere")];
        app.drop_tabs(&doomed);
        assert_eq!(names(&app), ["a", "c"]);
        assert_eq!(app.active, 1);
    }

    #[test]
    fn any_tab_switch_gives_the_keys_to_the_editor() {
        let mut app = with_tabs(&["a", "b"]);
        app.browsing = true;
        app.cycle(1);
        assert_eq!((app.active, app.browsing), (1, false));
        app.browsing = true;
        app.mouse.hot = paint::Target::Tab(0, false);
        app.tab();
        assert_eq!((app.active, app.browsing), (0, false));
    }

    #[test]
    fn carried_tab_goes_to_the_end_of_the_other_pane_and_takes_the_keys() {
        // Одна панель: показанная вкладка уходит в новую правую, слева показана соседка.
        let (mut tabs, mut panes, mut active) = (vec!['a', 'b', 'c'], Panes::default(), 1);
        assert!(panes.carry(&mut tabs, &mut active, 1, None));
        assert_eq!(tabs, ['a', 'c', 'b']);
        assert_eq!((panes.cut, active, panes.other), (Some(2), 2, 1));
        // Обратно: правая панель пустеет и закрывается.
        assert!(panes.carry(&mut tabs, &mut active, 2, None));
        assert_eq!(tabs, ['a', 'c', 'b']);
        assert_eq!((panes.cut, active), (None, 2));
        // В новую левую панель.
        let (mut tabs, mut panes, mut active) = (vec!['a', 'b', 'c'], Panes::default(), 0);
        assert!(panes.carry(&mut tabs, &mut active, 2, Some(false)));
        assert_eq!(tabs, ['c', 'a', 'b']);
        assert_eq!((panes.cut, active, panes.other), (Some(1), 0, 1));
        // Вкладка левой панели без клавиш - в правую; правая сохраняет свою показанную.
        let (mut tabs, mut panes, mut active) = (vec!['a', 'b', 'c', 'd'], split(2, 0), 3);
        assert!(panes.carry(&mut tabs, &mut active, 1, None));
        assert_eq!(tabs, ['a', 'c', 'd', 'b']);
        assert_eq!((panes.cut, active, panes.other), (Some(1), 3, 0));
        // В ту же сторону и из одной вкладки переносить некуда.
        assert!(!panes.carry(&mut tabs, &mut active, 3, Some(true)));
        let (mut tabs, mut panes, mut active) = (vec!['a'], Panes::default(), 0);
        assert!(!panes.carry(&mut tabs, &mut active, 0, None));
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
