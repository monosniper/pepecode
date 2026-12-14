//! Команды мыши: протяжки, начатые старым путём нажатия (границы, вкладка), нажатия подряд,
//! место и вид указателя, накопленный путь колеса и щипка.

use std::time::Instant;

use winit::{dpi::PhysicalPosition, window::CursorIcon};

use crate::editor::pointer::{Mouse, state::Drag};
use crate::paint::{self, Zone};

/// Жест, который начинает нажатие на границе.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
        self.drag = Some(Drag::Sizing(sizing));
    }

    /// Нажата вкладка в точке окна `from`, её левый верх - `spot`: её можно протянуть.
    pub(crate) fn press_tab(&mut self, from: (f64, f64), spot: (f32, f32)) {
        self.drag = Some(Drag::Tab { from, spot });
    }

    /// Нажатая вкладка отпущена или протяжка отменена; `true` - вкладку держали.
    pub(crate) fn take_tab_press(&mut self) -> bool {
        let tab = matches!(self.drag, Some(Drag::Tab { .. }));
        if tab {
            self.drag = None;
        }

        tab
    }

    /// Картинку тянут ладонью.
    pub(crate) fn panning(&self) -> bool {
        self.drag == Some(Drag::Picture)
    }

    /// Ползунок полосы держат.
    pub(crate) fn thumb_held(&self) -> bool {
        self.drag == Some(Drag::Thumb)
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
