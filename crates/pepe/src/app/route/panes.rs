//! Маршрутизация к панелям редактора и протяжке вкладок.

use std::{path::PathBuf, time::Instant};

use pepe_core::Cursor;

use crate::{
    app::App,
    editor::{
        layout::{layout, other_layout, scale},
        panes::{
            Panes, SHARE_MIN,
            tab_drag::{GLIDE_STEP, Strip, TAB_DRAG_START, TabDrop, ease},
        },
    },
    paint,
};

impl App {
    /// Раскладка окна по двум панелям: доля левой, какая раскладывается, что показано в другой.
    pub(crate) fn halve(&mut self) {
        let other = (self.tabs.panes().shown_other()).and_then(|other| self.tabs.get(other));
        self.split.halves = other.map(|_| paint::PaneSplit {
            share: self.tabs.panes().share,
            right: self.tabs.panes().right(self.tabs.active()),
        });
        self.split.other_viewer = other.is_some_and(|editor| !editor.buffer().is_supported());
        self.split.other_crumbs =
            (self.tabs.panes().shown_other()).is_some_and(|other| self.has_crumbs(other));
        if let Some(halves) = self.split.halves {
            self.painter.side(halves.right);
        }
    }

    /// Клавиши переходят к другой панели редактора; `right` - только к правой или левой.
    pub(crate) fn focus_pane(&mut self, right: Option<bool>) {
        let Some(other) = self.tabs.panes().shown_other() else {
            return;
        };
        if right.is_some_and(|right| right == self.tabs.panes().right(self.tabs.active())) {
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
    pub(crate) fn move_tab(
        &mut self,
        step: impl FnOnce(&mut Panes, &mut Vec<pepe_core::Editor>, &mut usize) -> bool,
    ) -> bool {
        let ghost = (self.tabs.tab_animation().ghost)
            .and_then(|(index, at)| Some((self.tabs.get(index)?.buffer().path().to_owned(), at)));
        let (panes, tabs, active) = self.tabs.parts_mut();
        if !step(panes, tabs, active) {
            return false;
        }
        let ghost = ghost.and_then(|(path, at)| Some((self.tabs.index_of(&path)?, at)));
        let glide = self.tabs.animation_mut();
        glide.shifts.fill((0.0, 0.0));
        glide.ghost = ghost;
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
        let path = self.tabs[index].buffer().path().to_owned();
        let asked = self.tabs.take_aside(&path);
        if asked && self.tabs.panes().right(index) == self.tabs.panes().right(self.tabs.active()) {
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
        self.tabs.panes_mut().share = share.clamp(SHARE_MIN, 1.0 - SHARE_MIN);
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

impl App {
    /// Нажатая вкладка идёт за указателем: дальше порога начинается протяжка, цель броска
    /// следует за указателем.
    pub(crate) fn pull_tab(&mut self) {
        let Some(mut drag) = self.tabs.tab_drag().copied() else {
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
            .tab_drag()
            .is_some_and(|old| old.moving && old.target == target);
        drag.target = target;
        self.tabs.set_tab_drag(Some(drag));
        if changed {
            self.update_cursor_icon();
        }
        // Призрак вкладки идёт за указателем.
        self.redraw();
    }

    /// Куда встанет вкладка `index`, если бросить её под указателем.
    pub(crate) fn tab_target(&mut self, index: usize) -> Option<TabDrop> {
        let len = self.tabs.len();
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
        (self.tabs.panes().cut.is_none() && len > 1 && index < len && inside(sheet) && x >= half)
            .then_some(TabDrop::Split)
    }

    /// Полосы вкладок панелей: своя и другой, если панелей две.
    pub(crate) fn strips(&self) -> Vec<Strip> {
        let Some(window) = self.surface.as_ref().map(|surface| surface.window()) else {
            return Vec::new();
        };
        let (len, right) = (self.tabs.len(), self.tabs.panes().right(self.tabs.active()));
        let own = (
            layout(window, self.split).tabs,
            right,
            self.tabs.panes().span(right, len),
            self.tabs.top(),
        );
        let other = other_layout(window, self.split).map(|other| {
            (
                other.tabs,
                !right,
                self.tabs.panes().span(!right, len),
                self.tabs.panes().other_top,
            )
        });

        std::iter::once(own).chain(other).collect()
    }

    /// Ряд вкладок под указателем для протягиваемой вкладки `dragged`: панель (`true` - правая),
    /// место броска в общем ряду.
    pub(crate) fn tab_slot(&mut self, dragged: usize) -> Option<(bool, usize)> {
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
        let tabs = &self.tabs[span.clone()];
        let room = (area.width, top);
        let slot = (self.painter).tab_slot(point, scale, tabs, room, inside);

        Some((right, span.start + slot))
    }

    /// Шаг сдвигов вкладок и призрака к их цели в кадре; `true` - ещё едут.
    pub(crate) fn animate_tabs(&mut self, now: Instant) -> bool {
        let len = self.tabs.len();
        let drag = (self.tabs.tab_drag().copied()).filter(|drag| drag.moving && drag.index < len);
        let glide = self.tabs.animation_mut();
        glide.shifts.resize(len, (0.0, 0.0));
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
        let at = self.mouse.window();
        let glide = self.tabs.animation_mut();
        let step = step.as_secs_f32();
        let mut done = true;
        for (shift, target) in glide.shifts.iter_mut().zip(targets) {
            done &= ease(&mut shift.0, target.0, step) & ease(&mut shift.1, target.1, step);
        }
        glide.ghost = match (drag, glide.ghost) {
            (Some(drag), _) => {
                let (left, top) = drag.spot;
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
        let Some(drag) = self.tabs.take_tab_drag() else {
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
        if self.tabs.take_tab_drag().is_some_and(|drag| drag.moving) {
            self.arrange();
            self.redraw();
        }
    }
}
