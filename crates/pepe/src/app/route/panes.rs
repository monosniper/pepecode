//! Маршрутизация к панелям редактора и протяжке вкладок.

use std::{path::PathBuf, time::Instant};

use pepe_core::Cursor;

use crate::{
    app::App,
    editor::{
        Tabs,
        layout::{layout, other_layout, scale},
        panes::{
            Panes,
            tab_drag::{Strip, TAB_DRAG_START, TabDrop},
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
        if !self.tabs.rearrange(step) {
            return false;
        }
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
        self.tabs.set_share(share);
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
        let Some(window) = self.screen() else {
            return;
        };
        let far = f64::from(scale(window, self.split)) * TAB_DRAG_START;
        let (at, strips) = (self.pointer(), self.strips());
        let sheet = layout(window, self.split).sheet;
        let (scale, painter) = (scale(window, self.split), &mut self.painter);
        let target =
            |tabs: &Tabs, index| tab_target(tabs, &strips, at, scale, painter, sheet, index);
        match self.tabs.pull_drag(at, far, target) {
            Some(true) => self.update_cursor_icon(),
            Some(false) => {}
            None => return,
        }
        // Призрак вкладки идёт за указателем.
        self.redraw();
    }

    /// Указатель в окне.
    fn pointer(&self) -> (f64, f64) {
        (self.mouse.window().x, self.mouse.window().y)
    }

    /// Полосы вкладок панелей: своя и другой, если панелей две.
    pub(crate) fn strips(&self) -> Vec<Strip> {
        let Some(window) = self.screen() else {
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

    /// Шаг сдвигов вкладок и призрака к их цели в кадре; `true` - ещё едут.
    pub(crate) fn animate_tabs(&mut self, now: Instant) -> bool {
        let scale = self.screen().map(|window| scale(window, self.split));
        let (strips, at) = (self.strips(), self.pointer());

        self.tabs
            .glide_tabs(now, &strips, scale, &mut self.painter, at)
    }

    /// Отпускание кнопки бросает протянутую вкладку в цель.
    pub(crate) fn drop_dragged_tab(&mut self) {
        let Some((index, right, slot, targeted)) = self.tabs.dropped() else {
            return;
        };
        let moved = targeted
            && self
                .move_tab(|panes, tabs, active| panes.drop_tab(tabs, active, index, right, slot));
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

/// Куда встанет вкладка `index`, если бросить её в точке `at`: в ряд полосы под ней или, при
/// одной панели, на правую половину листа `sheet` - в новую панель.
fn tab_target(
    tabs: &Tabs,
    strips: &[Strip],
    at: (f64, f64),
    scale: f32,
    painter: &mut paint::Painter,
    sheet: paint::Area,
    index: usize,
) -> Option<TabDrop> {
    let len = tabs.len();
    if let Some((right, slot)) =
        (tabs.slot_under(strips, at, scale, painter, index)).filter(|_| len > 0)
    {
        return Some(TabDrop::Row { right, slot });
    }
    let (x, y) = at;
    let inside = (sheet.left as f64..(sheet.left + sheet.width) as f64).contains(&x)
        && (sheet.top as f64..(sheet.top + sheet.height) as f64).contains(&y);
    let half = sheet.left as f64 + sheet.width as f64 / 2.0;
    (tabs.panes().cut.is_none() && len > 1 && index < len && inside && x >= half)
        .then_some(TabDrop::Split)
}
