//! Команды экрана настроек: показ раздела и строки, прокрутка колонки.

use std::time::Instant;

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

    /// Экран настроек закрывается; `true` - он был открыт.
    pub(crate) fn close_setup(&mut self) -> bool {
        self.dialog.keys.leave();
        self.dialog.shown.take().is_some()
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
