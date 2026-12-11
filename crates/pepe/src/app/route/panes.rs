//! Маршрутизация к панелям редактора и протяжке вкладок.

use std::{path::PathBuf, time::Instant};

use crate::{
    app::{App, screen},
    editor::panes::{
        Panes, Sides,
        tab_drag::{Strip, TAB_DRAG_START},
    },
    frame::derive::{layout, other_layout, scale},
    paint,
};

impl App {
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
        step: impl FnOnce(&mut Sides, &mut Vec<PathBuf>, &mut usize) -> bool,
    ) -> bool {
        let moved = self.command(
            |parts| &mut parts.panes,
            |panes, fx| panes.rearrange(step, fx),
        );
        if moved != Some(true) {
            return false;
        }
        self.focus(false);

        true
    }

    /// Граница между панелями ведёт к точке `x` окна.
    pub(crate) fn pull_panes(&mut self, x: f64) {
        let Some(window) = self.surface.as_ref().map(|surface| surface.window()) else {
            return;
        };
        let layout = layout(&self.parts, window);
        let (own, other) = (layout.own, layout.other);
        let gap = paint::pane_gap(&layout).map_or(0, |(_, gap)| gap) as f64;
        let left = own.left.min(other.left) as f64;
        let room = (own.width + other.width) as f64;
        let share = ((x - left - gap / 2.0) / room.max(1.0)) as f32;
        self.parts.panes.set_share(share);
        window.request_redraw();
    }
}

impl App {
    /// Нажатая вкладка идёт за указателем: дальше порога начинается протяжка, цель броска
    /// следует за указателем.
    pub(crate) fn pull_tab(&mut self) {
        let Some(window) = screen(&self.surface) else {
            return;
        };
        let far = f64::from(scale(&self.parts, window)) * TAB_DRAG_START;
        let (at, strips) = (self.pointer(), self.strips());
        let sheet = layout(&self.parts, window).sheet;
        let (scale, painter) = (scale(&self.parts, window), &mut self.painter);
        let texts = self.parts.texts.ordered(self.parts.panes.tabs());
        let target = |panes: &Panes, index| {
            panes.drop_target((&texts, &strips), at, scale, painter, sheet, index)
        };
        match self.parts.panes.pull_drag(at, far, target) {
            Some(true) => self.update_cursor_icon(),
            Some(false) => {}
            None => return,
        }
        // Призрак вкладки идёт за указателем.
        self.redraw();
    }

    /// Указатель в окне.
    fn pointer(&self) -> (f64, f64) {
        (self.parts.mouse.window().x, self.parts.mouse.window().y)
    }

    /// Полосы вкладок панелей: своя и другой, если панелей две.
    pub(crate) fn strips(&self) -> Vec<Strip> {
        let Some(window) = screen(&self.surface) else {
            return Vec::new();
        };
        let (len, right) = (
            self.parts.panes.len(),
            self.parts.panes.sides().right(self.parts.panes.active()),
        );
        let own = (
            layout(&self.parts, window).tabs,
            right,
            self.parts.panes.sides().span(right, len),
            self.parts.panes.top(),
        );
        let other = other_layout(&self.parts, window).map(|other| {
            (
                other.tabs,
                !right,
                self.parts.panes.sides().span(!right, len),
                self.parts.panes.sides().other_top,
            )
        });

        std::iter::once(own).chain(other).collect()
    }

    /// Шаг сдвигов вкладок и призрака к их цели в кадре; `true` - ещё едут.
    pub(crate) fn animate_tabs(&mut self, now: Instant) -> bool {
        let scale = screen(&self.surface).map(|window| scale(&self.parts, window));
        let (strips, at) = (self.strips(), self.pointer());

        let texts = self.parts.texts.ordered(self.parts.panes.tabs());
        (self.parts.panes).glide_tabs(&texts, now, &strips, scale, &mut self.painter, at)
    }

    /// Отпускание кнопки бросает протянутую вкладку в цель.
    pub(crate) fn drop_dragged_tab(&mut self) {
        let Some((index, right, slot, targeted)) = self.parts.panes.dropped() else {
            return;
        };
        if targeted {
            self.move_tab(|panes, tabs, active| panes.drop_tab(tabs, active, index, right, slot));
        }
        self.redraw();
    }

    /// Протяжка вкладки отменяется: вкладка остаётся на месте, призрак и соседи доезжают туда же.
    pub(crate) fn cancel_tab_drag(&mut self) {
        if self
            .parts
            .panes
            .take_tab_drag()
            .is_some_and(|drag| drag.moving)
        {
            self.redraw();
        }
    }
}
