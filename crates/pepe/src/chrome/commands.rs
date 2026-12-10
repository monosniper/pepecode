//! Команды обвязки окна: всплывающий список и модальное окошко, их протяжка, место, открывшее
//! открытое, скрытые виды мест, ответы окошек нехватки.

use std::time::Instant;

use winit::dpi::PhysicalPosition;

use crate::chrome::{
    Chrome,
    menu::Menu,
    modal::{Modal, ModalDrag},
    need::{Installed, Lack, Missing},
    toggle_buttons::{OpenOverlay, Source},
};

impl Chrome {
    /// Открывает всплывающий список `menu` вместо открытого.
    pub(crate) fn show_menu(&mut self, menu: Menu) {
        self.menu = Some(menu);
    }

    /// Закрывает всплывающий список и отдаёт его.
    pub(crate) fn take_menu(&mut self) -> Option<Menu> {
        self.menu.take()
    }

    /// Открытое модальное окошко.
    pub(crate) fn modal(&self) -> Option<&Modal> {
        self.modal.as_ref()
    }

    /// Открытое модальное окошко для правки.
    pub(crate) fn modal_mut(&mut self) -> Option<&mut Modal> {
        self.modal.as_mut()
    }

    /// Открывает модальное окошко `modal` вместо открытого.
    pub(crate) fn show_modal(&mut self, modal: Modal) {
        self.modal = Some(modal);
    }

    /// Закрывает модальное окошко и отдаёт его.
    pub(crate) fn take_modal(&mut self) -> Option<Modal> {
        self.modal.take()
    }

    /// Экран настроек.
    pub(crate) fn setup(&self) -> &crate::chrome::settings_dialog::Setup {
        &self.setup
    }

    /// Экран настроек для правки.
    pub(crate) fn setup_mut(&mut self) -> &mut crate::chrome::settings_dialog::Setup {
        &mut self.setup
    }

    /// Скрытые виды мест в списке мест.
    pub(crate) fn usages_hidden(&self) -> u8 {
        self.usages_hidden
    }

    /// Виды мест `hidden` скрыты.
    pub(crate) fn hide_usages(&mut self, hidden: u8) {
        self.usages_hidden = hidden;
    }

    /// Место, открывшее открытое; `None` - забыть.
    pub(crate) fn put_opener(&mut self, opener: Option<(Source, OpenOverlay)>) {
        self.opener = opener;
    }

    /// Нажата шапка окошка `which` к `now` в точке окна `at`: начинается протяжка; `true` -
    /// второе нажатие подряд.
    pub(crate) fn head_press(
        &mut self,
        which: ModalDrag,
        now: Instant,
        at: PhysicalPosition<f64>,
    ) -> bool {
        let again = self.head_clicks.press(now, which) > 1;
        if again {
            self.head_clicks.reset();
        } else {
            self.moving = Some((which, at));
        }

        again
    }

    /// Указатель перешёл в `to` при протяжке окошка: сдвиг окошка, откуда и куда.
    pub(crate) fn head_pull(
        &mut self,
        to: PhysicalPosition<f64>,
    ) -> Option<(&mut (f32, f32), PhysicalPosition<f64>)> {
        let (which, from) = self.moving?;
        self.moving = Some((which, to));

        Some((self.shift_of(which), from))
    }

    /// Пропуск окошка нехватки `lack` выбран раньше или открыто другое окошко.
    pub(crate) fn need_declined(&self, lack: &Lack) -> bool {
        self.need.declined.contains(lack) || self.modal.is_some()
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
