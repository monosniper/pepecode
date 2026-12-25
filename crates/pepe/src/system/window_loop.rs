//! Цикл окна, отделённый от самого окна: передаёт события исполнителю, запускает работы и собирает
//! просьбы к окну.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_lib::keymap::key_press::{self, KeyPress};
use winit::event::{ElementState, Ime, MouseButton, WindowEvent};

use super::{System, WakeFn, worker_threads::WorkerThreads};
use crate::exec::{
    Exec, WindowOp,
    input::{Button, CursorIcon, Mods, Preedit, TextInput},
    view::{Point, Rect, WindowView},
};

/// Наименьшее время между пробуждениями, если срок не исчез и после пробуждения или идёт анимация,
/// а композитор не просит кадров.
pub(super) const MIN_WAKE_INTERVAL: Duration = Duration::from_millis(50);

const OUTSIDE: Point = Point { x: -1.0, y: -1.0 };

#[derive(Debug, PartialEq)]
pub(super) struct WindowRequests {
    /// До какого времени спать; `None` - пока не придёт событие.
    pub(super) sleep_until: Option<Instant>,
    pub(super) redraw: bool,
    /// Вид курсора, если он сменился.
    pub(super) cursor_icon: Option<CursorIcon>,
    /// Перенос, размер и кнопки окна.
    pub(super) window: Vec<WindowOp>,
    /// Просьбы к методу ввода (IME).
    pub(super) ime: Vec<ImeRequest>,
    pub(super) exit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ImeRequest {
    /// Ждёт ли редактор текста: без этого метод ввода выключен.
    Allow(bool),
    /// Место курсора в окне.
    Caret(Rect),
}

pub(super) struct WindowLoop {
    pub(super) exec: Exec,
    system: Arc<dyn System>,
    workers: WorkerThreads,
    view: WindowView,
    pointer: Point,
    /// Исполнитель ещё не знает о последнем движении указателя: движения подряд передаются ему
    /// одним, последним.
    pointer_moved: bool,
    mods: Mods,
    /// Вид курсора, который уже получило окно.
    cursor_icon: Option<CursorIcon>,
    is_ime_allowed: bool,
    /// Место курсора, о котором знает метод ввода.
    text_caret: Option<Rect>,
    /// Номер показанного кадра.
    shown_frame: usize,
    last_wake: Option<Instant>,
}

impl WindowLoop {
    pub(super) fn new(
        system: Arc<dyn System>,
        root: PathBuf,
        view: WindowView,
        wake: WakeFn,
    ) -> Self {
        let mut exec = Exec::new(system.clone(), root, view, false);
        exec.start();

        WindowLoop {
            exec,
            workers: WorkerThreads::new(system.clone(), wake),
            system,
            view,
            pointer: OUTSIDE,
            pointer_moved: false,
            mods: Mods::NONE,
            cursor_icon: None,
            is_ime_allowed: false,
            text_caret: None,
            shown_frame: 0,
            last_wake: None,
        }
    }

    /// Передаёт исполнителю событие окна, кроме клавиш и перерисовки; `maximized` - развёрнуто ли
    /// окно.
    pub(super) fn event(&mut self, event: &WindowEvent, maximized: bool) {
        if let WindowEvent::CursorMoved { position, .. } = event {
            (self.pointer, self.pointer_moved) = (
                Point {
                    x: position.x,
                    y: position.y,
                },
                true,
            );
            return;
        }
        self.deliver_pointer_move();
        match event {
            WindowEvent::CloseRequested => self.exec.close_requested(),
            WindowEvent::Resized(size) => self.set_window_view(WindowView {
                width: f64::from(size.width),
                height: f64::from(size.height),
                maximized,
                ..self.view
            }),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.set_scale(*scale_factor);
            }
            WindowEvent::Focused(focused) => self.set_window_view(WindowView {
                focused: *focused,
                ..self.view
            }),
            WindowEvent::ModifiersChanged(mods) => {
                self.mods = key_press::mods(mods.state());
                self.exec.modifiers(self.mods);
            }
            WindowEvent::CursorLeft { .. } => {
                self.pointer = OUTSIDE;
                self.exec.pointer_left();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Right => Button::Right,
                    MouseButton::Middle => Button::Middle,
                    MouseButton::Back => Button::Back,
                    MouseButton::Forward => Button::Forward,
                    MouseButton::Other(_) => return,
                };
                match state {
                    ElementState::Pressed => self.exec.press(self.pointer, button),
                    ElementState::Released => self.exec.release(self.pointer, button),
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                self.exec.wheel(self.pointer, *delta, *phase);
            }
            WindowEvent::Ime(ime) => self.compose(ime),
            WindowEvent::PinchGesture { delta, phase, .. } => self.exec.pinch(*delta, *phase),
            _ => {}
        }
    }

    /// Передаёт исполнителю текст метода ввода. Место курсора в нём `winit` даёт в байтах.
    fn compose(&mut self, ime: &Ime) {
        let input = match ime {
            Ime::Enabled => return,
            Ime::Disabled => TextInput::Preedit(Preedit::default()),
            Ime::Preedit(text, caret) => TextInput::Preedit(Preedit {
                text: text.clone(),
                caret: caret.map(|(_, end)| {
                    let text_before = text.get(..end).unwrap_or(text);

                    text_before.chars().count()
                }),
            }),
            Ime::Commit(text) => TextInput::Composed(text.clone()),
        };
        self.exec.compose(input);
    }

    /// Что сказать методу ввода: включить его или выключить, где курсор. Прерванный набор система
    /// забывает, когда метод ввода выключают и включают снова.
    fn ime_requests(&mut self) -> Vec<ImeRequest> {
        let is_dropped = self.exec.take_dropped_composition();
        let is_allowed = self.exec.awaits_text();
        let was_allowed = std::mem::replace(&mut self.is_ime_allowed, is_allowed);
        let mut requests = Vec::new();
        if was_allowed && (!is_allowed || is_dropped) {
            requests.push(ImeRequest::Allow(false));
        }
        if is_allowed && (!was_allowed || is_dropped) {
            requests.push(ImeRequest::Allow(true));
            // Включённый заново метод ввода прежнего места не помнит.
            self.text_caret = None;
        }
        let text_caret = self.exec.text_caret().filter(|_| is_allowed);
        if let Some(caret) = text_caret.filter(|_| text_caret != self.text_caret) {
            requests.push(ImeRequest::Caret(caret));
            self.text_caret = text_caret;
        }

        requests
    }

    /// Окно перешло на экран с другим масштабом; новый размер приходит следом своим событием.
    pub(super) fn set_scale(&mut self, scale: f64) {
        self.set_window_view(WindowView { scale, ..self.view });
    }

    fn set_window_view(&mut self, view: WindowView) {
        if view != self.view {
            self.view = view;
            self.exec.window(view);
        }
    }

    /// Передаёт исполнителю последнее движение указателя. Нужно перед другим вводом, кадром и сном.
    fn deliver_pointer_move(&mut self) {
        if std::mem::take(&mut self.pointer_moved) {
            self.exec.move_pointer(self.pointer);
        }
    }

    pub(super) fn mods(&self) -> Mods {
        self.mods
    }

    pub(super) fn key(&mut self, key_press: &KeyPress) {
        self.deliver_pointer_move();
        self.exec.key(key_press);
    }

    /// Цикл разбудили: передаёт исполнителю готовые итоги работ, значения подписок и ответы
    /// процессов.
    pub(super) fn receive_background(&mut self) {
        while let Some(finished_work) = self.workers.try_finished() {
            self.exec.work_finished(finished_work);
        }
        while self.exec.receive_background() {}
    }

    /// Композитор просит кадр: если идёт анимация, исполнитель рисует его на текущий момент.
    pub(super) fn frame(&mut self) {
        self.deliver_pointer_move();
        if self.exec.is_animating() {
            self.wake();
        }
        self.shown_frame = self.exec.frame_count();
    }

    fn wake(&mut self) {
        self.exec.wake();
        self.last_wake = Some(self.exec.now());
    }

    /// Когда будить исполнителя: его ближайший срок. Если его уже будили после этого срока, а срок
    /// остался, - через `MIN_WAKE_INTERVAL`.
    fn next_wake(&mut self) -> Option<Instant> {
        let deadline = self.exec.sleep_until()?;

        Some(match self.last_wake {
            Some(last_wake) if deadline <= last_wake => last_wake + MIN_WAKE_INTERVAL,
            _ => deadline,
        })
    }

    /// Готовит цикл ко сну: будит исполнителя, если срок наступил, запускает взятые работы и
    /// возвращает просьбы к окну.
    pub(super) fn prepare_sleep(&mut self) -> WindowRequests {
        self.deliver_pointer_move();
        let mut wake_at = self.next_wake();
        if wake_at.is_some_and(|at| at <= self.system.now()) {
            self.wake();
            wake_at = self.next_wake();
        }
        for work in self.exec.take_works() {
            self.workers.start(work);
        }
        let cursor_icon =
            Some(self.exec.cursor_icon()).filter(|icon| self.cursor_icon != Some(*icon));
        self.cursor_icon = cursor_icon.or(self.cursor_icon);

        WindowRequests {
            sleep_until: wake_at,
            redraw: self.exec.is_animating() || self.exec.frame_count() != self.shown_frame,
            cursor_icon,
            window: self.exec.take_window_ops(),
            ime: self.ime_requests(),
            exit: self.exec.should_close(),
        }
    }

    /// Цикл кончился: ждёт конца работ, которые должны его дождаться. Если выхода не просили, окно
    /// пропало само, и правки пишутся в аварийные копии.
    pub(super) fn shut_down(&mut self) {
        if !self.exec.should_close() {
            self.exec.handle_window_lost();
        }
        loop {
            for work in self.exec.take_works() {
                self.workers.start(work);
            }
            if self.exec.should_close() {
                return;
            }
            let Some(finished_work) = self.workers.wait() else {
                return;
            };
            self.exec.work_finished(finished_work);
        }
    }
}
