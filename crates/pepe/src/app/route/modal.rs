//! Маршрутизация к модальным окошкам и окошкам нехватки программ.

use std::{path::PathBuf, time::Instant};

use winit::{dpi::PhysicalPosition, event_loop::ActiveEventLoop, keyboard::Key};

use crate::{
    app::App,
    chrome::modal::{
        BOTH, DROP_RESCUED, Decision, GO, Kind, Modal, ModalAction, ModalDrag, REPLACE, RESET_KEYS,
        RESTORE, SAVE, SKIP, Unencodable, View, drag::pulled, key, modal_decision,
    },
    files::{
        file_moves::{CollisionPolicy, Transfer},
        save_and_close::AfterSave,
    },
    paint::{Focus, ModalSpot},
    project::{rescue::Rescue, welcome::Project},
};

impl App {
    /// Окошко о несохранённых правках файлов `paths` при закрытии окна (`exit`) или вкладок.
    pub(crate) fn ask_unsaved(&mut self, exit: bool, paths: Vec<PathBuf>) {
        // Повторное закрытие окна не сбрасывает уже отмеченное.
        if exit
            && matches!(
                self.chrome.modal(),
                Some(Modal {
                    kind: Kind::Unsaved { exit: true, .. },
                    ..
                })
            )
        {
            return;
        }
        let files = paths.into_iter().map(|path| (path, true)).collect();
        self.open_modal(Kind::Unsaved { exit, files }, Focus::Button(SAVE));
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
        self.chrome.show_modal(Modal { kind, focus });
        self.redraw();
    }

    /// Закрывает окошко окна любым путём и отдаёт его.
    pub(crate) fn close_modal(&mut self) -> Option<Modal> {
        let modal = self.chrome.take_modal()?;
        self.redraw();

        Some(modal)
    }

    /// Окошко для отрисовки: окна либо вопрос о файле показанной вкладки.
    pub(crate) fn modal_view(&self) -> Option<View> {
        self.chrome
            .modal()
            .map(|modal| modal.view(self.files.tree().root()))
    }

    /// Клавиша при открытом окошке окна.
    pub(crate) fn modal_key(&mut self, pressed: &Key, event_loop: &ActiveEventLoop) {
        let Some(modal) = self.chrome.modal() else {
            return;
        };
        let shift = self.mouse.modifiers().shift_key();
        match key(modal.focus, pressed, shift, modal.shape()) {
            ModalAction::Stay => {}
            ModalAction::Moved(focus) => {
                if let Some(modal) = self.chrome.modal_mut() {
                    modal.focus = focus;
                }
                self.redraw();
            }
            ModalAction::Press(button) => self.modal_press(button, event_loop),
            ModalAction::Toggle(row) => self.modal_toggle(row),
        }
    }

    /// Нажатие в окошке: окна, если оно открыто, иначе вопроса о файле.
    pub(crate) fn modal_click(&mut self, spot: ModalSpot, event_loop: &ActiveEventLoop) {
        if spot == ModalSpot::Head {
            return self.head_press(ModalDrag::Dialog);
        }
        if !self.chrome.modal_shown() {
            if let ModalSpot::Button(button) = spot {
                self.answer(button, event_loop);
            }
            return;
        }
        match spot {
            ModalSpot::Button(button) => self.modal_press(button, event_loop),
            ModalSpot::Check(row) => self.modal_toggle(row),
            // Крестик - то же, что кнопка Esc.
            ModalSpot::Close => match self.chrome.modal().and_then(|modal| modal.shape().2) {
                Some(cancel) => self.modal_press(cancel, event_loop),
                None => drop(self.close_modal()),
            },
            ModalSpot::Head => {}
        }
    }

    pub(crate) fn modal_toggle(&mut self, row: usize) {
        match self.chrome.modal_mut() {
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
        self.redraw();
    }

    pub(crate) fn modal_press(&mut self, button: usize, event_loop: &ActiveEventLoop) {
        let Some(modal) = self.close_modal() else {
            return;
        };
        match modal.kind {
            Kind::Trash(path, _) if button == 1 => self.trash_now(path),
            Kind::Trash(..) => {}
            Kind::Rescued(found) if button == RESTORE => {
                self.project(Project::Rescue(Rescue::Restore(found)));
            }
            Kind::Rescued(_) if button == DROP_RESCUED => {
                self.project(Project::Rescue(Rescue::Discard));
            }
            Kind::Rescued(_) => {}
            Kind::Reread(path, encoding) if button == GO => self.reread(path, encoding),
            Kind::Unencodable(asked) if button == GO => {
                self.save_in(asked.path, pepe_core::Encoding::UTF8);
            }
            Kind::Reread(..) | Kind::Unencodable(_) => {}
            Kind::Need(asked) => self.need_press(asked, button),
            Kind::ResetKeys(_) if button == RESET_KEYS => self.keys_reset_all(),
            Kind::ResetKeys(_) => {}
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
            Kind::Unsaved { exit, files } => match (modal_decision(&files, button), exit) {
                (Decision::Cancel, _) => {}
                (Decision::Discard, true) => self.follow(AfterSave::Exit, event_loop),
                (Decision::Discard, false) => {
                    let paths: Vec<PathBuf> = files.into_iter().map(|(path, _)| path).collect();
                    self.drop_tabs(&paths);
                }
                (Decision::Save(on, _), true) => {
                    let next = self.guard.quit(on);
                    self.follow(next, event_loop);
                }
                (Decision::Save(on, off), false) => {
                    self.drop_tabs(&off);
                    self.tabs.close_after_save(&on);
                    let next = self.guard.save(Some(on));
                    self.follow(next, event_loop);
                }
            },
        }
    }
}

impl App {
    /// Нажатие в шапке модалки `which`: начало протяжки; двойное возвращает её посреди окна.
    pub(crate) fn head_press(&mut self, which: ModalDrag) {
        if self
            .chrome
            .head_press(which, Instant::now(), self.mouse.window())
        {
            *self.chrome.shift_of(which) = (0.0, 0.0);
            return self.redraw();
        }
        self.update_cursor_icon();
    }

    /// Указатель перешёл в `to`: модалка, которую тянут, едет за ним.
    pub(crate) fn head_pull(&mut self, to: PhysicalPosition<f64>) {
        let Some((shift, from)) = self.chrome.head_pull(to) else {
            return;
        };
        *shift = pulled(*shift, from, to);
        self.redraw();
    }
}
