//! Команды экрана настроек: показ раздела и строки, прокрутка колонки, итоги проверок.

use std::time::Instant;

use crate::{
    chrome::Chrome, config::settings::Settings, editor::scroll::WheelInput,
    platform::environment::Requirement,
};

impl Chrome {
    /// Экран настроек открывается на разделе `section` со строкой `row`; `now` - действующие
    /// настройки.
    pub(crate) fn open_setup(&mut self, section: usize, row: usize, now: &Settings) {
        self.setup.shown = Some((section, row));
        self.setup.scroll.reset();
        self.setup.keys.leave();
        self.card_styles(now);
    }

    /// Выбрана строка `row` раздела `section`.
    pub(crate) fn pick_setup_row(&mut self, section: usize, row: usize) {
        self.setup.shown = Some((section, row));
    }

    /// Экран настроек закрывается; `true` - он был открыт.
    pub(crate) fn close_setup(&mut self) -> bool {
        self.setup.keys.leave();
        self.setup.shown.take().is_some()
    }

    /// Колонка раздела сдвигается так, чтобы строка в `from..to` была видна в `view` пикселях.
    pub(crate) fn reveal_setup(&mut self, from: f64, to: f64, view: f64) {
        self.setup.scroll.reveal(from, to, view);
    }

    /// Колесо над колонкой раздела с наибольшим сдвигом `last`; `true` - она сдвинулась.
    pub(crate) fn wheel_setup(&mut self, wheel: WheelInput, now: Instant, last: f64) -> bool {
        self.setup.scroll.wheel_to(wheel, now, last)
    }

    /// Шаг доезда колонки раздела; `true` - ещё едет.
    pub(crate) fn step_setup(&mut self, last: f64, now: Instant) -> bool {
        self.setup.scroll.step_to(last, now)
    }

    /// Отчёт о подключениях устарел.
    pub(crate) fn forget_report(&mut self) {
        self.setup.report.clear();
    }

    /// Пришёл итог проверки окружения.
    pub(crate) fn environment_checked(&mut self, needs: Vec<Requirement>) {
        self.setup.needs = Some(needs);
    }
}
