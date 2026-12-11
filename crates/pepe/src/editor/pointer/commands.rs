//! Команды мыши: начало и конец жестов (протяжка границ, ползунка, выделения), нажатия подряд,
//! место и вид указателя, накопленный путь колеса и щипка.

use std::time::Instant;

use winit::{dpi::PhysicalPosition, window::CursorIcon};

use crate::editor::pointer::Mouse;
use crate::paint::{self, Zone};
use pepe_core::Cursor;

/// Жест, который начинает нажатие на границе.
pub(crate) enum Sizing {
    /// Граница предпросмотра справа.
    Aside,
    /// Граница колонки авторов строк.
    Blame,
    /// Граница панели файлов.
    Panel,
    /// Граница между панелями редактора.
    Panes,
}

impl Mouse {
    /// Нажатие на границе `zone` к `now`; `true` - второе подряд.
    pub(crate) fn grip_press(&mut self, zone: Zone, now: Instant) -> bool {
        self.grip_clicks.press(now, zone) > 1
    }

    /// Нажатие на границе начинает протяжку `sizing`.
    pub(crate) fn start_sizing(&mut self, sizing: Sizing) {
        match sizing {
            Sizing::Aside => self.sizing = true,
            Sizing::Blame => self.blame_sizing = true,
            Sizing::Panel => self.resizing = true,
            Sizing::Panes => self.pane_sizing = true,
        }
    }

    /// Тянут границу панели файлов, колонки авторов или предпросмотра.
    pub(crate) fn border(&self) -> Option<crate::layout::msg::Sizing> {
        use crate::layout::msg::Sizing;
        match (self.resizing, self.blame_sizing, self.sizing) {
            (true, ..) => Some(Sizing::Panel),
            (_, true, _) => Some(Sizing::Blame),
            (.., true) => Some(Sizing::Preview),
            _ => None,
        }
    }

    /// Нажата вкладка в точке окна `from`, её левый верх - `spot`: её можно протянуть.
    pub(crate) fn press_tab(&mut self, from: (f64, f64), spot: (f32, f32)) {
        self.tab = Some((from, spot));
    }

    /// Нажатая вкладка: место нажатия и её левый верх.
    pub(crate) fn tab_press(&self) -> Option<((f64, f64), (f32, f32))> {
        self.tab
    }

    /// Нажатая вкладка отпущена или протяжка отменена; `true` - вкладку держали.
    pub(crate) fn take_tab_press(&mut self) -> bool {
        self.tab.take().is_some()
    }

    /// Нажатие в тексте на `cursor` к `now`: которое подряд.
    pub(crate) fn text_press(&mut self, cursor: Cursor, now: Instant) -> usize {
        self.clicks.press(now, cursor)
    }

    /// Нажатия в тексте считаются заново.
    pub(crate) fn reset_clicks(&mut self) {
        self.clicks.reset();
    }

    /// Протяжка выделения в тексте началась или нет.
    pub(crate) fn set_dragging(&mut self, dragging: bool) {
        self.dragging = dragging;
    }

    /// Левая кнопка отпущена: жесты кончились. Тянули ли картинку и границу между панелями.
    pub(crate) fn release(&mut self) -> (bool, bool) {
        let panned = self.panning.take().is_some();
        self.input_drag = None;
        (self.sizing, self.resizing, self.dragging) = (false, false, false);
        self.blame_sizing = false;

        (panned, std::mem::take(&mut self.pane_sizing))
    }

    /// Ползунок полосы отпущен; `true` - его держали.
    pub(crate) fn drop_thumb(&mut self) -> bool {
        self.grabbed.take().is_some()
    }

    /// Ползунок взят на `grip` пикселей ниже своего верха.
    pub(crate) fn grab_thumb(&mut self, grip: f64) {
        self.grabbed = Some(grip);
    }

    /// Картинку тянут ладонью.
    pub(crate) fn panning(&self) -> bool {
        self.panning.is_some()
    }

    /// Ползунок полосы держат.
    pub(crate) fn thumb_held(&self) -> bool {
        self.grabbed.is_some()
    }

    /// Нажатие в заголовке окна к `now`; `true` - второе подряд, нажатия считаются заново.
    pub(crate) fn title_press(&mut self, now: Instant) -> bool {
        let again = self.title_clicks.press(now, ()) > 1;
        if again {
            self.title_clicks.reset();
        }

        again
    }

    /// Указатель над частью окна `zone`, в точке области редактора `at`; вид указателя
    /// `aimed`, подсказка `tip` и цель `hot` по карте кадра. Прежняя часть окна и сменилась ли
    /// цель.
    pub(crate) fn place(
        &mut self,
        (zone, at): (Zone, PhysicalPosition<f64>),
        (aimed, tip, hot): (CursorIcon, Option<paint::Tip>, paint::Target),
    ) -> (Zone, bool) {
        let old = std::mem::replace(&mut self.zone, zone);
        self.at = at;
        (self.aimed, self.tip) = (aimed, tip);

        (old, std::mem::replace(&mut self.hot, hot) != hot)
    }

    /// Вид указателя по карте кадра.
    pub(crate) fn aimed(&self) -> CursorIcon {
        self.aimed
    }

    /// Указатель выглядит как `icon`; `true` - сменился.
    pub(crate) fn set_icon(&mut self, icon: CursorIcon) -> bool {
        std::mem::replace(&mut self.icon, icon) != icon
    }

    /// Шаг автопрокрутки к `now`: время прошлого шага.
    pub(crate) fn drag_tick(&mut self, now: Instant) -> Option<Instant> {
        self.dragged.replace(now)
    }

    /// Автопрокрутка стоит.
    pub(crate) fn drag_rest(&mut self) {
        self.dragged = None;
    }

    /// Путь колеса с Ctrl `lines`; целых шагов по `unit` строк набралось.
    pub(crate) fn zoom_swipe(&mut self, lines: f64, unit: f64) -> f64 {
        self.zoom_drag += lines;
        let steps = (self.zoom_drag / unit).trunc();
        self.zoom_drag -= steps * unit;

        steps
    }

    /// Пальцы отпущены: путь колеса с Ctrl забыт.
    pub(crate) fn zoom_swipe_end(&mut self) {
        self.zoom_drag = 0.0;
    }

    /// Щипок на `delta`; целых шагов по `unit` набралось.
    pub(crate) fn pinch_by(&mut self, delta: f64, unit: f64) -> f64 {
        self.pinch += delta;
        let steps = (self.pinch / unit).trunc();
        self.pinch -= steps * unit;

        steps
    }

    /// Щипок кончился.
    pub(crate) fn pinch_end(&mut self) {
        self.pinch = 0.0;
    }
}
