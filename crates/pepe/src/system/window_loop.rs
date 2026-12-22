//! Цикл окна без окна: события - исполнителю, от него - просьбы к окну.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_lib::keymap::key_press::{self, KeyPress};
use winit::event::{ElementState, MouseButton, WindowEvent};

use super::{System, WakeFn, worker_threads::WorkerThreads};
use crate::exec::{
    Exec, WindowOp,
    input::{Button, CursorIcon, Mods},
    view::{Point, WindowView},
};

/// Не чаще этого будит срок, который пробуждение не сняло, и плавное движение в окне, которому
/// композитор кадров не даёт.
pub(super) const MIN_WAKE_INTERVAL: Duration = Duration::from_millis(50);

/// Точка вне окна.
const OUTSIDE: Point = Point { x: -1.0, y: -1.0 };

/// Просьбы к окну перед сном.
#[derive(Debug, PartialEq)]
pub(super) struct WindowRequests {
    /// До какого срока спать; `None` - до события.
    pub(super) sleep_until: Option<Instant>,
    pub(super) redraw: bool,
    /// Сменившийся вид курсора.
    pub(super) cursor_icon: Option<CursorIcon>,
    /// Перенос, размер и кнопки окна.
    pub(super) window: Vec<WindowOp>,
    pub(super) exit: bool,
}

pub(super) struct WindowLoop {
    pub(super) exec: Exec,
    system: Arc<dyn System>,
    workers: WorkerThreads,
    view: WindowView,
    /// Где указатель.
    pointer: Point,
    /// Указатель сдвинут, исполнитель об этом ещё не знает: движения подряд идут одним, последним.
    pointer_moved: bool,
    mods: Mods,
    /// Вид курсора у окна.
    cursor_icon: Option<CursorIcon>,
    /// Который кадр исполнителя показан.
    shown_frame: usize,
    /// Время последнего пробуждения исполнителя.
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
            shown_frame: 0,
            last_wake: None,
        }
    }

    /// Событие окна, кроме клавиш и перерисовки; `maximized` - развёрнуто ли окно.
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
                self.set_window_view(WindowView {
                    scale: *scale_factor,
                    ..self.view
                })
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
            WindowEvent::PinchGesture { delta, phase, .. } => self.exec.pinch(*delta, *phase),
            _ => {}
        }
    }

    fn set_window_view(&mut self, view: WindowView) {
        if view != self.view {
            self.view = view;
            self.exec.window(view);
        }
    }

    /// Последнее движение указателя - исполнителю: перед прочим вводом, кадром и сном.
    fn deliver_pointer_move(&mut self) {
        if std::mem::take(&mut self.pointer_moved) {
            self.exec.move_pointer(self.pointer);
        }
    }

    pub(super) fn mods(&self) -> Mods {
        self.mods
    }

    pub(super) fn key(&mut self, pressed: &KeyPress) {
        self.deliver_pointer_move();
        self.exec.key(pressed);
    }

    /// Разбудили: итоги работ и пришедшее само - исполнителю.
    pub(super) fn receive_background(&mut self) {
        while let Some(done) = self.workers.try_finished() {
            self.exec.work_finished(done);
        }
        while self.exec.receive_background() {}
    }

    /// Композитор ждёт кадра: плавно движущееся - на своё место к этому времени.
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

    /// Когда будить: срок исполнителя, а уже разбуженный им и не снятый - через
    /// `MIN_WAKE_INTERVAL`.
    fn next_wake(&mut self) -> Option<Instant> {
        let at = self.exec.sleep_until()?;

        Some(match self.last_wake {
            Some(woken) if at <= woken => woken + MIN_WAKE_INTERVAL,
            _ => at,
        })
    }

    /// Перед сном: наступившие сроки, взятые работы - очередям работ, просьбы - окну.
    pub(super) fn prepare_sleep(&mut self) -> WindowRequests {
        self.deliver_pointer_move();
        let mut until = self.next_wake();
        if until.is_some_and(|at| at <= self.system.now()) {
            self.wake();
            until = self.next_wake();
        }
        for work in self.exec.take_works() {
            self.workers.start(work);
        }
        let cursor_icon =
            Some(self.exec.cursor_icon()).filter(|position| self.cursor_icon != Some(*position));
        self.cursor_icon = cursor_icon.or(self.cursor_icon);

        WindowRequests {
            sleep_until: until,
            redraw: self.exec.is_animating() || self.exec.frame_count() != self.shown_frame,
            cursor_icon,
            window: self.exec.take_window_ops(),
            exit: self.exec.should_close(),
        }
    }

    /// Цикл кончился: начатые записи доходят до конца. Выхода не просили - окно пропало само,
    /// правки записаны в аварийные копии.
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
            let Some(done) = self.workers.wait() else {
                return;
            };
            self.exec.work_finished(done);
        }
    }
}
