//! Команды обвязки окна: протяжка экрана настроек, место, открывшее открытое, ответы окошек
//! нехватки.

use std::time::Instant;

use winit::dpi::PhysicalPosition;

use crate::chrome::{
    Chrome,
    modal::drag::pulled,
    need::{Installed, Lack, Missing},
    toggle_buttons::{OpenOverlay, Source},
};

impl Chrome {
    /// Экран настроек.
    pub(crate) fn setup(&self) -> &crate::chrome::settings_dialog::Setup {
        &self.setup
    }

    /// Место, открывшее открытое; `None` - забыть.
    pub(crate) fn put_opener(&mut self, opener: Option<(Source, OpenOverlay)>) {
        self.opener = opener;
    }

    /// Нажата шапка экрана настроек к `now` в точке окна `at`: начинается протяжка; второе
    /// нажатие подряд (`true`) возвращает экран посреди окна.
    pub(crate) fn head_press(&mut self, now: Instant, at: PhysicalPosition<f64>) -> bool {
        let again = self.head_clicks.press(now, ()) > 1;
        if again {
            self.head_clicks.reset();
            self.setup.shift = (0.0, 0.0);
        } else {
            self.moving = Some(at);
        }

        again
    }

    /// Указатель перешёл в `to` при протяжке экрана настроек: экран едет за ним; `false` - его
    /// не тянут.
    pub(crate) fn head_pull(&mut self, to: PhysicalPosition<f64>) -> bool {
        let Some(from) = self.moving.replace(to) else {
            return false;
        };
        self.setup.shift = pulled(self.setup.shift, from, to);

        true
    }

    /// Пропуск окошка нехватки `lack` выбран раньше.
    pub(crate) fn need_declined(&self, lack: &Lack) -> bool {
        self.need.declined.contains(lack)
    }

    /// Окошко нехватки `lack` больше не показывается.
    pub(crate) fn decline(&mut self, lack: Lack) {
        self.need.declined.insert(lack);
    }

    /// Установка сервера `name` разрешена.
    pub(crate) fn allow(&mut self, name: &'static str) {
        self.need.allowed.insert(name);
    }

    /// Установка сервера `name` разрешена раньше.
    pub(crate) fn allowed(&self, name: &str) -> bool {
        self.need.allowed.contains(name)
    }

    /// Чем ставить недостающее.
    pub(crate) fn installer(&self) -> fn(Missing) -> Installed {
        self.need.install
    }
}
