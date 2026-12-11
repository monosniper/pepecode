//! Команды экрана настроек: показ раздела и строки, прокрутка колонки.

use std::time::Instant;

use crate::app::Fx;
use crate::chrome::setup::toggle_buttons::OpenOverlay;
use crate::editor::panes::msg::PanesMsg;
use crate::{chrome::setup::Setup, config::settings::Settings, editor::scroll::WheelInput};

impl Setup {
    /// Экран настроек открывается на разделе `section` со строкой `row`; `now` - действующие
    /// настройки.
    pub(crate) fn open_setup(&mut self, section: usize, row: usize, now: &Settings) {
        self.dialog.shown = Some((section, row));
        self.dialog.scroll.reset();
        self.dialog.keys.leave();
        self.card_styles(now);
    }

    /// Выбрана строка `row` раздела `section`.
    pub(crate) fn pick_setup_row(&mut self, section: usize, row: usize) {
        self.dialog.shown = Some((section, row));
    }

    /// Экран настроек закрывается любым путём (C21 шаг 14): набранное в поле значения
    /// записывается, был открыт - область редактора открыта.
    pub(crate) fn close(&mut self, fx: &mut Fx<Self>) {
        self.submit_gitlab(fx);
        self.dialog.keys.leave();
        if self.dialog.shown.take().is_some() {
            self.forget_opener(OpenOverlay::Setup);
            fx.to(PanesMsg::Cover(false));
            fx.redraw();
        }
    }

    /// Колонка раздела сдвигается так, чтобы строка в `from..to` была видна в `view` пикселях.
    pub(crate) fn reveal_setup(&mut self, from: f64, to: f64, view: f64) {
        self.dialog.scroll.reveal(from, to, view);
    }

    /// Колесо над колонкой раздела с наибольшим сдвигом `last`; `true` - она сдвинулась.
    pub(crate) fn wheel_setup(&mut self, wheel: WheelInput, now: Instant, last: f64) -> bool {
        self.dialog.scroll.wheel_to(wheel, now, last)
    }

    /// Шаг доезда колонки раздела; `true` - ещё едет.
    pub(crate) fn step_setup(&mut self, last: f64, now: Instant) -> bool {
        self.dialog.scroll.step_to(last, now)
    }
}
