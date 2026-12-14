//! Ввод указателя от окна (C27): нажатие, отпускание, движение и колесо - сообщения `Mouse` со
//! слоями всех компонентов; нажатие и колесо - после факта `Acted`, как клавиша.

use winit::event::{MouseScrollDelta, TouchPhase};

use super::{App, InputKind};
use crate::editor::pointer::msg::{Button, MouseMsg, Scroll};

impl App {
    /// Нажатие кнопки `button` в точке окна `at`.
    pub(crate) fn press(&mut self, at: (f64, f64), button: Button) {
        let layers = self.layers();
        let press = MouseMsg::Press { button, at, layers };
        self.input(Some(InputKind::Button), press.into());
    }

    /// Отпускание кнопки `button` в точке окна `at`.
    pub(crate) fn release(&mut self, at: (f64, f64), button: Button) {
        self.input(None, MouseMsg::Release { button, at }.into());
    }

    /// Указатель сдвинулся в точку окна `at`.
    pub(crate) fn pointer(&mut self, at: (f64, f64)) {
        let layers = self.layers();
        self.input(None, MouseMsg::Moved { at, layers }.into());
    }

    /// Колесо или тачпад сдвинулись на `delta` в фазе `phase`.
    pub(crate) fn roll(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
        let delta = match delta {
            MouseScrollDelta::LineDelta(across, along) => Scroll {
                across: f64::from(across),
                along: f64::from(along),
                pixels: false,
                ended: phase == TouchPhase::Ended,
            },
            MouseScrollDelta::PixelDelta(pixels) => Scroll {
                across: pixels.x,
                along: pixels.y,
                pixels: true,
                ended: phase == TouchPhase::Ended,
            },
        };
        let layers = self.layers();
        self.input(
            Some(InputKind::Wheel),
            MouseMsg::Wheel { delta, layers }.into(),
        );
    }
}
