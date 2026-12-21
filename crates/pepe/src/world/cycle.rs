//! Цикл окна без окна: события - исполнителю, от него - просьбы к окну.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_lib::keymap::pressed::{self, Pressed};
use winit::event::{ElementState, MouseButton, WindowEvent};

use super::{Wake, World, lanes::Lanes};
use crate::exec::{
    Exec, WindowOp,
    input::{Button, Cursor, Mods},
    view::{Point, WindowView},
};

/// Не чаще этого будит срок, который пробуждение не сняло, и доезд в окне, которому композитор
/// кадров не даёт.
pub(super) const PACE: Duration = Duration::from_millis(50);

/// Точка вне окна.
const OUTSIDE: Point = Point { x: -1.0, y: -1.0 };

/// Просьбы к окну перед сном.
#[derive(Debug, PartialEq)]
pub(super) struct Asks {
    /// До какого срока спать; `None` - до события.
    pub(super) until: Option<Instant>,
    pub(super) redraw: bool,
    /// Сменившийся вид курсора.
    pub(super) cursor: Option<Cursor>,
    /// Перенос, размер и кнопки окна.
    pub(super) window: Vec<WindowOp>,
    pub(super) exit: bool,
}

pub(super) struct Cycle {
    pub(super) exec: Exec,
    world: Arc<dyn World>,
    lanes: Lanes,
    view: WindowView,
    /// Где указатель.
    at: Point,
    mods: Mods,
    /// Вид курсора у окна.
    cursor: Option<Cursor>,
    /// Который кадр исполнителя показан.
    shown: usize,
    /// Время последнего пробуждения исполнителя.
    woken: Option<Instant>,
}

impl Cycle {
    pub(super) fn new(world: Arc<dyn World>, root: PathBuf, view: WindowView, wake: Wake) -> Self {
        let mut exec = Exec::new(world.clone(), root, view, false);
        exec.start();

        Cycle {
            exec,
            lanes: Lanes::new(world.clone(), wake),
            world,
            view,
            at: OUTSIDE,
            mods: Mods::NONE,
            cursor: None,
            shown: 0,
            woken: None,
        }
    }

    /// Событие окна, кроме клавиш и перерисовки; `maximized` - развёрнуто ли окно.
    pub(super) fn event(&mut self, event: &WindowEvent, maximized: bool) {
        match event {
            WindowEvent::CloseRequested => self.exec.close_requested(),
            WindowEvent::Resized(size) => self.look(WindowView {
                width: f64::from(size.width),
                height: f64::from(size.height),
                maximized,
                ..self.view
            }),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => self.look(WindowView {
                scale: *scale_factor,
                ..self.view
            }),
            WindowEvent::Focused(focused) => self.look(WindowView {
                focused: *focused,
                ..self.view
            }),
            WindowEvent::ModifiersChanged(mods) => {
                self.mods = pressed::mods(mods.state());
                self.exec.modifiers(self.mods);
            }
            WindowEvent::CursorMoved { position, .. } => self.point(Point {
                x: position.x,
                y: position.y,
            }),
            WindowEvent::CursorLeft { .. } => {
                self.at = OUTSIDE;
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
                    ElementState::Pressed => self.exec.press(self.at, button),
                    ElementState::Released => self.exec.release(self.at, button),
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                self.exec.wheel(self.at, *delta, *phase);
            }
            WindowEvent::PinchGesture { delta, phase, .. } => self.exec.pinch(*delta, *phase),
            _ => {}
        }
    }

    fn look(&mut self, view: WindowView) {
        if view != self.view {
            self.view = view;
            self.exec.window(view);
        }
    }

    fn point(&mut self, at: Point) {
        self.at = at;
        self.exec.move_pointer(at);
    }

    pub(super) fn mods(&self) -> Mods {
        self.mods
    }

    pub(super) fn key(&mut self, pressed: &Pressed) {
        self.exec.key(pressed);
    }

    /// Разбудили: итоги работ и пришедшее само - исполнителю.
    pub(super) fn news(&mut self) {
        while let Some(done) = self.lanes.ready() {
            self.exec.work_finished(done);
        }
        while self.exec.receive_background() {}
    }

    /// Композитор ждёт кадра: едущее - на своё место к этому времени.
    pub(super) fn frame(&mut self) {
        if self.exec.is_animating() {
            self.wake();
        }
        self.shown = self.exec.frame_count();
    }

    fn wake(&mut self) {
        self.exec.wake();
        self.woken = Some(self.exec.now());
    }

    /// Когда будить: срок исполнителя, а уже разбуженный им и не снятый - через `PACE`.
    fn due(&mut self) -> Option<Instant> {
        let at = self.exec.sleep_until()?;

        Some(match self.woken {
            Some(woken) if at <= woken => woken + PACE,
            _ => at,
        })
    }

    /// Перед сном: наступившие сроки, взятые работы - полосам, просьбы - окну.
    pub(super) fn rest(&mut self) -> Asks {
        let mut until = self.due();
        if until.is_some_and(|at| at <= self.world.now()) {
            self.wake();
            until = self.due();
        }
        for work in self.exec.take_works() {
            self.lanes.start(work);
        }
        let cursor = Some(self.exec.cursor()).filter(|cursor| self.cursor != Some(*cursor));
        self.cursor = cursor.or(self.cursor);

        Asks {
            until,
            redraw: self.exec.is_animating() || self.exec.frame_count() != self.shown,
            cursor,
            window: self.exec.take_window_ops(),
            exit: self.exec.should_close(),
        }
    }

    /// Цикл кончился: начатые записи доходят до конца. Выхода не просили - окно пропало само,
    /// правки спасены.
    pub(super) fn end(&mut self) {
        if !self.exec.should_close() {
            self.exec.handle_window_lost();
        }
        loop {
            for work in self.exec.take_works() {
                self.lanes.start(work);
            }
            if self.exec.should_close() {
                return;
            }
            let Some(done) = self.lanes.wait() else {
                return;
            };
            self.exec.work_finished(done);
        }
    }
}
