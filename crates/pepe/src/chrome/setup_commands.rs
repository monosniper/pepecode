//! Команды экрана настроек и действующих настроек: показ раздела и строки, прокрутка колонки,
//! очередь записи файла настроек, применённый текст, итоги проверок.

use std::{thread::JoinHandle, time::Instant};

use crate::{
    chrome::{Chrome, settings::Settings},
    editor::scroll::WheelInput,
    platform::environment::Requirement,
};

/// Значение настройки для записи: `None` удаляет строки ключа.
pub(crate) type Value = (String, Option<String>);

impl Chrome {
    /// Экран настроек открывается на разделе `section` со строкой `row`.
    pub(crate) fn open_setup(&mut self, section: usize, row: usize) {
        self.setup.shown = Some((section, row));
        self.setup.scroll.reset();
        self.setup.keys.leave();
        self.card_styles();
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

    /// Текст файла настроек `text` применён.
    pub(crate) fn applied(&mut self, text: String) {
        self.setup.applied = text;
    }

    /// Значения, ждавшие конца записи файла настроек или вкладок.
    pub(crate) fn take_pending(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.setup.pending)
    }

    /// Значения `values` ждут конца идущей записи.
    pub(crate) fn defer(&mut self, values: Vec<Value>) {
        self.setup.pending.extend(values);
    }

    /// Файл настроек пишет поток `writer`.
    pub(crate) fn writing_settings(&mut self, writer: JoinHandle<()>) {
        self.setup.settings_writer = Some(writer);
    }

    /// Действующие настройки - `settings`; возвращает прежние.
    pub(crate) fn replace_settings(&mut self, settings: Settings) -> Settings {
        std::mem::replace(&mut self.settings, settings)
    }

    /// Размер кода в пунктах до следующего чтения файла настроек.
    pub(crate) fn set_code_size(&mut self, size: f32) {
        self.settings.code_size = Some(size);
    }

    #[cfg(test)]
    pub(crate) fn tune(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings);
    }
}
