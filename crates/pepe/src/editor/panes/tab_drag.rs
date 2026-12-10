//! Протяжка вкладки: место броска в ряду или в новой панели, призрак и доезд соседей.

use std::{
    ops::Range,
    time::{Duration, Instant},
};

use crate::paint;
use crate::{
    app::App,
    editor::{
        layout::layout,
        layout::{other_layout, scale},
    },
};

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
pub(crate) struct TabDragAnimation {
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
    /// Нажатая вкладка идёт за указателем: дальше порога начинается протяжка, цель броска
    /// следует за указателем.
    pub(crate) fn pull_tab(&mut self) {
        let Some(mut drag) = self.tabs.drag else {
            return;
        };
        let Some(window) = self.surface.as_ref().map(|surface| surface.window()) else {
            return;
        };
        let at = self.mouse.window();
        let far = f64::from(scale(window, self.split)) * TAB_DRAG_START;
        drag.moving |= (at.x - drag.from.0).hypot(at.y - drag.from.1) > far;
        if !drag.moving {
            return;
        }
        let target = self.tab_target(drag.index);
        let changed = !self
            .tabs
            .drag
            .is_some_and(|old| old.moving && old.target == target);
        drag.target = target;
        self.tabs.drag = Some(drag);
        if changed {
            self.update_cursor_icon();
        }
        // Призрак вкладки идёт за указателем.
        self.redraw();
    }

    /// Куда встанет вкладка `index`, если бросить её под указателем.
    fn tab_target(&mut self, index: usize) -> Option<TabDrop> {
        let len = self.tabs.list.len();
        if let Some((right, slot)) = self.tab_slot(index).filter(|_| len > 0) {
            return Some(TabDrop::Row { right, slot });
        }
        let window = self.surface.as_ref()?.window();
        let (x, y) = (self.mouse.window().x, self.mouse.window().y);
        let inside = |area: paint::Area| {
            (area.left as f64..(area.left + area.width) as f64).contains(&x)
                && (area.top as f64..(area.top + area.height) as f64).contains(&y)
        };
        let sheet = layout(window, self.split).sheet;
        let half = sheet.left as f64 + sheet.width as f64 / 2.0;
        (self.tabs.panes.cut.is_none() && len > 1 && index < len && inside(sheet) && x >= half)
            .then_some(TabDrop::Split)
    }

    /// Полосы вкладок панелей: своя и другой, если панелей две.
    fn strips(&self) -> Vec<Strip> {
        let Some(window) = self.surface.as_ref().map(|surface| surface.window()) else {
            return Vec::new();
        };
        let (len, right) = (
            self.tabs.list.len(),
            self.tabs.panes.right(self.tabs.active),
        );
        let own = (
            layout(window, self.split).tabs,
            right,
            self.tabs.panes.span(right, len),
            self.tabs.top,
        );
        let other = other_layout(window, self.split).map(|other| {
            (
                other.tabs,
                !right,
                self.tabs.panes.span(!right, len),
                self.tabs.panes.other_top,
            )
        });

        std::iter::once(own).chain(other).collect()
    }

    /// Ряд вкладок под указателем для протягиваемой вкладки `dragged`: панель (`true` - правая),
    /// место броска в общем ряду.
    fn tab_slot(&mut self, dragged: usize) -> Option<(bool, usize)> {
        let window = self.surface.as_ref()?.window();
        let scale = scale(window, self.split);
        let (x, y) = (self.mouse.window().x, self.mouse.window().y);
        let (area, right, span, top) = self.strips().into_iter().find(|(area, ..)| {
            let (left, top) = (area.left as f64, area.top as f64);
            (left..left + area.width as f64).contains(&x)
                && (top..top + area.height as f64).contains(&y)
        })?;
        let point = (x - area.left as f64, y - area.top as f64);
        let inside = span.contains(&dragged).then(|| dragged - span.start);
        let tabs = &self.tabs.list[span.clone()];
        let room = (area.width, top);
        let slot = (self.painter).tab_slot(point, scale, tabs, room, inside);

        Some((right, span.start + slot))
    }

    /// Шаг сдвигов вкладок и призрака к их цели в кадре; `true` - ещё едут.
    pub(crate) fn animate_tabs(&mut self, now: Instant) -> bool {
        let len = self.tabs.list.len();
        let glide = &mut self.tabs.tab_animation;
        glide.shifts.resize(len, (0.0, 0.0));
        let drag = (self.tabs.drag).filter(|drag| drag.moving && drag.index < len);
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
            let tabs = &self.tabs.list[span.clone()];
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
                let tabs = &self.tabs.list[span.clone()];
                let shifts = (self.painter).tab_spread(scale, tabs, width, inside, gap);
                targets[span].copy_from_slice(&shifts);
            }
        }
        let glide = &mut self.tabs.tab_animation;
        let step = step.as_secs_f32();
        let mut done = true;
        for (shift, target) in glide.shifts.iter_mut().zip(targets) {
            done &= ease(&mut shift.0, target.0, step) & ease(&mut shift.1, target.1, step);
        }
        glide.ghost = match (drag, glide.ghost) {
            (Some(drag), _) => {
                let (left, top) = drag.spot;
                let at = self.mouse.window();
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
        let Some(drag) = self.tabs.drag.take() else {
            return;
        };
        if !drag.moving {
            return;
        }
        let (right, slot) = match drag.target {
            Some(TabDrop::Row { right, slot, .. }) => (right, slot),
            Some(TabDrop::Split) => (true, self.tabs.list.len()),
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
        if self.tabs.drag.take().is_some_and(|drag| drag.moving) {
            self.arrange();
            self.redraw();
        }
    }
}
