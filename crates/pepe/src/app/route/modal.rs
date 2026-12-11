//! Маршрутизация к модальным окошкам и окошкам нехватки программ.

use std::{path::PathBuf, time::Instant};

use pepe_ui::keys::Mods;
use winit::dpi::PhysicalPosition;

use crate::{
    app::App,
    chrome::modal::{
        BOTH, DROP_RESCUED, Decision, GO, Kind, Modal, ModalAction, ModalDrag, REPLACE, RESTORE,
        SAVE, SKIP, Unencodable, View, key, modal_decision,
    },
    chrome::popup::msg::PopupAnswer,
    files::file_moves::{CollisionPolicy, Transfer},
    guard::AfterSave,
    keymap::pressed::Pressed,
    paint::{Focus, ModalSpot},
    project::{rescue::Rescue, welcome::Project},
};

impl App {
    /// Окошко о несохранённых правках файлов `paths` при закрытии окна.
    pub(crate) fn ask_unsaved(&mut self, paths: Vec<PathBuf>) {
        // Повторное закрытие окна не сбрасывает уже отмеченное.
        if matches!(
            self.parts.chrome.modal(),
            Some(Modal {
                kind: Kind::Unsaved { exit: true, .. },
                ..
            })
        ) {
            return;
        }
        let files = paths.into_iter().map(|path| (path, true)).collect();
        let kind = Kind::Unsaved {
            exit: true,
            files,
            asker: None,
        };
        self.open_modal(kind, Focus::Button(SAVE));
    }

    /// Окошко удаления `path` в корзину.
    pub(crate) fn ask_trash(&mut self, path: PathBuf, dir: bool) {
        self.open_modal(Kind::Trash(path, dir), Focus::Button(1));
    }

    /// Окошко о первом занятом месте переноса или копирования `transfer`.
    pub(crate) fn ask_taken(&mut self, transfer: Transfer) {
        self.open_modal(Kind::Taken(transfer, false), Focus::Button(BOTH));
    }

    /// Окошко: перечитать файл `path` с правками в кодировке `encoding`.
    pub(crate) fn ask_reread(&mut self, path: PathBuf, encoding: pepe_core::Encoding) {
        self.open_modal(Kind::Reread(path, encoding), Focus::Button(GO));
    }

    /// Окошко о знаке, которого нет в кодировке файла.
    pub(crate) fn ask_unencodable(&mut self, asked: Unencodable) {
        self.open_modal(Kind::Unencodable(asked), Focus::Button(GO));
    }

    /// Окошко правок, найденных после сбоя.
    pub(crate) fn ask_rescued(&mut self, found: Vec<crate::project::rescue_files::RescuedFile>) {
        self.open_modal(Kind::Rescued(found), Focus::Button(RESTORE));
    }

    /// Окошко нехватки программы.
    pub(crate) fn ask_need(&mut self, asked: crate::chrome::need::Asked, focus: Focus) {
        self.open_modal(Kind::Need(asked), focus);
    }

    pub(crate) fn open_modal(&mut self, kind: Kind, focus: Focus) {
        self.close_menu();
        // Прежнее окошко с вопросом снимается: спросившему - отказ.
        if let Some(Modal {
            kind: Kind::Unsaved {
                asker: Some(asker), ..
            },
            ..
        }) = self.parts.chrome.take_modal()
        {
            let dismissed = PopupAnswer::Dismissed;
            self.within(
                |parts| &mut parts.chrome,
                |_, fx| fx.answer(asker, dismissed),
            );
        }
        self.parts.chrome.show_modal(Modal { kind, focus });
        self.redraw();
    }

    /// Закрывает окошко окна любым путём и отдаёт его.
    pub(crate) fn close_modal(&mut self) -> Option<Modal> {
        let modal = self.parts.chrome.take_modal()?;
        self.redraw();

        Some(modal)
    }

    /// Окошко для отрисовки: окна либо вопрос о файле показанной вкладки.
    pub(crate) fn modal_view(&self) -> Option<View> {
        self.parts
            .chrome
            .modal()
            .map(|modal| modal.view(self.parts.files.tree().root()))
    }

    /// Клавиша при открытом окошке окна.
    pub(crate) fn modal_key(&mut self, pressed: &Pressed) {
        let Some(modal) = self.parts.chrome.modal() else {
            return;
        };
        let shift = pressed.mods.has(Mods::SHIFT);
        match key(modal.focus, &pressed.logical, shift, modal.shape()) {
            ModalAction::Stay => {}
            ModalAction::Moved(focus) => {
                self.parts.chrome.focus_modal(focus);
                self.redraw();
            }
            ModalAction::Press(button) => self.modal_press(button),
            ModalAction::Toggle(row) => self.modal_toggle(row),
        }
    }

    /// Нажатие в окошке: окна, если оно открыто, иначе вопроса о файле.
    pub(crate) fn modal_click(&mut self, spot: ModalSpot) {
        if spot == ModalSpot::Head {
            return self.head_press(ModalDrag::Dialog);
        }
        if !self.parts.chrome.modal_shown() {
            if let ModalSpot::Button(button) = spot {
                self.answer(button);
            }
            return;
        }
        match spot {
            ModalSpot::Button(button) => self.modal_press(button),
            ModalSpot::Check(row) => self.modal_toggle(row),
            // Крестик - то же, что кнопка Esc.
            ModalSpot::Close => match self.parts.chrome.modal().and_then(|modal| modal.shape().2) {
                Some(cancel) => self.modal_press(cancel),
                None => drop(self.close_modal()),
            },
            ModalSpot::Head => {}
        }
    }

    pub(crate) fn modal_toggle(&mut self, row: usize) {
        self.parts.chrome.toggle_modal(row);
        self.redraw();
    }

    pub(crate) fn modal_press(&mut self, button: usize) {
        let Some(modal) = self.close_modal() else {
            return;
        };
        match modal.kind {
            Kind::Trash(path, _) if button == 1 => self.trash_now(path),
            Kind::Rescued(found) if button == RESTORE => {
                self.project(Project::Rescue(Rescue::Restore(found)));
            }
            Kind::Rescued(_) if button == DROP_RESCUED => {
                self.project(Project::Rescue(Rescue::Discard));
            }
            Kind::Reread(path, encoding) if button == GO => self.reread(path, encoding),
            Kind::Unencodable(asked) if button == GO => {
                self.save_in(asked.path, pepe_core::Encoding::UTF8);
            }
            Kind::Trash(..) | Kind::Rescued(_) | Kind::Reread(..) | Kind::Unencodable(_) => {}
            Kind::Need(asked) => self.need_press(asked, button),
            Kind::ResetKeys(_) => self.keys_reset_all(button),
            Kind::Taken(mut transfer, all) => {
                let take = match button {
                    REPLACE => CollisionPolicy::Replace,
                    SKIP => CollisionPolicy::Skip,
                    BOTH => CollisionPolicy::Copy,
                    _ => return,
                };
                transfer.answer(take, all);
                self.proceed(transfer);
            }
            Kind::Unsaved {
                files,
                asker: Some(asker),
                ..
            } => {
                let checks = files.iter().map(|(_, on)| *on).collect();
                let pressed = PopupAnswer::Pressed { button, checks };
                self.within(|parts| &mut parts.chrome, |_, fx| fx.answer(asker, pressed));
            }
            Kind::Unsaved { files, .. } => match modal_decision(&files, button) {
                Decision::Cancel => {}
                Decision::Discard => self.follow(AfterSave::Exit),
                Decision::Save(on, _) => {
                    let next = self.parts.guard.quit(on);
                    self.follow(next);
                }
            },
        }
    }
}

impl App {
    /// Нажатие в шапке модалки `which`: начало протяжки; двойное возвращает её посреди окна.
    pub(crate) fn head_press(&mut self, which: ModalDrag) {
        if self
            .parts
            .chrome
            .head_press(which, Instant::now(), self.parts.mouse.window())
        {
            return self.redraw();
        }
        self.update_cursor_icon();
    }

    /// Указатель перешёл в `to`: модалка, которую тянут, едет за ним.
    pub(crate) fn head_pull(&mut self, to: PhysicalPosition<f64>) {
        if self.parts.chrome.head_pull(to) {
            self.redraw();
        }
    }
}
