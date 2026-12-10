//! Команды обвязки окна: всплывающий список и модальное окошко, их протяжка, место, открывшее
//! открытое, скрытые виды мест, ответы окошек нехватки.

use std::time::Instant;

use winit::dpi::PhysicalPosition;

use crate::chrome::{
    Chrome,
    menu::Menu,
    modal::{Kind, Modal, ModalDrag, drag::pulled},
    need::{Installed, Lack, Missing},
    toggle_buttons::{OpenOverlay, Source},
};

impl Chrome {
    /// Открывает всплывающий список `menu` вместо открытого.
    pub(crate) fn show_menu(&mut self, menu: Menu) {
        self.menu = Some(menu);
    }

    /// Убирает открытый список и отдаёт его; место, открывшее его, забывается.
    pub(crate) fn drop_menu(&mut self) -> Option<Menu> {
        let menu = self.menu.take()?;
        let opened = match menu.completing() {
            true => OpenOverlay::Completion,
            false => OpenOverlay::Menu,
        };
        self.forget_opener(opened);

        Some(menu)
    }

    /// Открытое модальное окошко.
    pub(crate) fn modal(&self) -> Option<&Modal> {
        self.modal.as_ref()
    }

    /// Фокус открытого окошка - на кнопке или строке `focus`.
    pub(crate) fn focus_modal(&mut self, focus: crate::paint::Focus) {
        if let Some(modal) = &mut self.modal {
            modal.focus = focus;
        }
    }

    /// Строка-галочка `row` открытого окошка переключается.
    pub(crate) fn toggle_modal(&mut self, row: usize) {
        match &mut self.modal {
            Some(Modal {
                kind: Kind::Unsaved { files, .. },
                ..
            }) => {
                if let Some((_, on)) = files.get_mut(row) {
                    *on = !*on;
                }
            }
            Some(Modal {
                kind: Kind::Taken(_, all),
                ..
            }) => *all = !*all,
            _ => {}
        }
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

    /// Скрытые виды мест в списке мест.
    pub(crate) fn usages_hidden(&self) -> u8 {
        self.usages_hidden
    }

    /// Место, открывшее открытое; `None` - забыть.
    pub(crate) fn put_opener(&mut self, opener: Option<(Source, OpenOverlay)>) {
        self.opener = opener;
    }

    /// Нажата шапка окошка `which` к `now` в точке окна `at`: начинается протяжка; второе
    /// нажатие подряд (`true`) возвращает окошко посреди окна.
    pub(crate) fn head_press(
        &mut self,
        which: ModalDrag,
        now: Instant,
        at: PhysicalPosition<f64>,
    ) -> bool {
        let again = self.head_clicks.press(now, which) > 1;
        if again {
            self.head_clicks.reset();
            *self.shift_of(which) = (0.0, 0.0);
        } else {
            self.moving = Some((which, at));
        }

        again
    }

    /// Указатель перешёл в `to` при протяжке окошка: окошко едет за ним; `false` - окошко не
    /// тянут.
    pub(crate) fn head_pull(&mut self, to: PhysicalPosition<f64>) -> bool {
        let Some((which, from)) = self.moving else {
            return false;
        };
        self.moving = Some((which, to));
        let shift = self.shift_of(which);
        *shift = pulled(*shift, from, to);

        true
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
