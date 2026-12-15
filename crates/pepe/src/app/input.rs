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

    /// Указатель ушёл из окна. Композитор может снять захват указателя, не прислав отпускание
    /// кнопки.
    pub(crate) fn pointer_left(&mut self) {
        // Указатель вне окна: после кадра под ним ничего нет; протяжки кончились там,
        // где он был последним.
        let last = self.parts.mouse.window();
        self.parts
            .mouse
            .moved_to(winit::dpi::PhysicalPosition::new(-1.0, -1.0));
        if self.parts.mouse.take_tab_press() {
            let cancel = crate::editor::panes::msg::TabDragStep::Cancel;
            self.send(crate::editor::panes::msg::PanesMsg::DragTab(cancel));
        }
        self.send(crate::files::msg::FilesMsg::CancelDrag);
        self.release((last.x, last.y), Button::Left);
        self.hover(false);
        // Подсветка гаснет, когда указатель ушёл из окна.
        if self.parts.mouse.forget_hot() {
            self.painter.hover(self.parts.mouse.hovered_target());
            self.redraw();
        }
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
