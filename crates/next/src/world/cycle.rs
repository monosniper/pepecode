//! Цикл окна без окна: события - исполнителю, от него - просьбы к окну.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_lib::{
    editor::scroll::{WheelInput, wheel_of},
    keymap::pressed::{self, Pressed},
};
use pepe_ui::keys::{self, Mods};
use winit::event::{ElementState, MouseButton, WindowEvent};

use super::{Wake, World, lanes::Lanes};
use crate::exec::{
    Exec,
    input::{Button, Cursor, KeyName, Stroke},
    view::{Point, WindowView},
};

/// Не чаще этого будит срок, который пробуждение не сняло, и доезд в окне, которому композитор
/// кадров не даёт.
const PACE: Duration = Duration::from_millis(50);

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

/// Сочетание клавиш нажатия.
fn stroke(pressed: &Pressed) -> Stroke {
    let key = match pressed.stroke().map(|stroke| stroke.key) {
        Some(keys::KeyName::Letter(letter)) => {
            KeyName::Letter(char::from(letter.to_ascii_lowercase()))
        }
        Some(keys::KeyName::Digit(digit)) => KeyName::Digit(digit),
        Some(keys::KeyName::F(number)) => KeyName::F(number),
        Some(keys::KeyName::Enter) => KeyName::Enter,
        Some(keys::KeyName::Tab) => KeyName::Tab,
        Some(keys::KeyName::Esc) => KeyName::Esc,
        Some(keys::KeyName::Backspace) => KeyName::Backspace,
        Some(keys::KeyName::Left) => KeyName::Left,
        Some(keys::KeyName::Right) => KeyName::Right,
        Some(keys::KeyName::Up) => KeyName::Up,
        Some(keys::KeyName::Down) => KeyName::Down,
        Some(keys::KeyName::PageDown) => KeyName::PageDown,
        _ => KeyName::Other,
    };

    Stroke {
        ctrl: pressed.mods.has(Mods::CTRL),
        alt: pressed.mods.has(Mods::ALT),
        shift: pressed.mods.has(Mods::SHIFT),
        key,
    }
}

/// Набранный нажатием текст: без Ctrl, Alt и Super и без управляющих знаков.
fn typed(pressed: &Pressed) -> Option<&str> {
    let held = [Mods::CTRL, Mods::ALT, Mods::SUPER];
    let plain = !held.into_iter().any(|it| pressed.mods.has(it));
    let text = pressed.text.as_deref();

    text.filter(|text| plain && !text.chars().any(char::is_control))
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
            WindowEvent::ModifiersChanged(mods) => self.mods = pressed::mods(mods.state()),
            WindowEvent::CursorMoved { position, .. } => self.point(Point {
                x: position.x,
                y: position.y,
            }),
            WindowEvent::CursorLeft { .. } => self.point(OUTSIDE),
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button,
                ..
            } => {
                let button = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Right => Button::Right,
                    _ => return,
                };
                self.exec.press(self.at, button);
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                let line = self.exec.seen().look().line() as f64;
                match wheel_of(*delta, *phase, line) {
                    WheelInput::Push(lines) | WheelInput::Drag(lines) => {
                        self.exec.wheel(self.at, lines);
                    }
                    WheelInput::Release => {}
                }
            }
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
        self.exec.pointer(at);
    }

    pub(super) fn mods(&self) -> Mods {
        self.mods
    }

    pub(super) fn key(&mut self, pressed: &Pressed) {
        if !pressed.is_modifier() {
            self.exec.key(stroke(pressed), typed(pressed));
        }
    }

    /// Разбудили: итоги работ и пришедшее само - исполнителю.
    pub(super) fn news(&mut self) {
        while let Some(done) = self.lanes.ready() {
            self.exec.done(done);
        }
        while self.exec.arrive() {}
    }

    /// Композитор ждёт кадра: едущее - на своё место к этому времени.
    pub(super) fn frame(&mut self) {
        if self.exec.moving() {
            self.wake();
        }
        self.shown = self.exec.frames();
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
            redraw: self.exec.moving() || self.exec.frames() != self.shown,
            cursor,
            exit: self.exec.closed(),
        }
    }

    /// Цикл кончился: начатые записи доходят до конца. Выхода не просили - окно пропало само,
    /// правки спасены.
    pub(super) fn end(&mut self) {
        if !self.exec.closed() {
            self.exec.abandon();
        }
        loop {
            for work in self.exec.take_works() {
                self.lanes.start(work);
            }
            if self.exec.closed() {
                return;
            }
            let Some(done) = self.lanes.wait() else {
                return;
            };
            self.exec.done(done);
        }
    }
}
