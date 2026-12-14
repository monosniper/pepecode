//! Маршрутизация команд редактору: правка, прокрутка, переходы, раскладка.

use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    app::{App, screen},
    editor::{
        panes::msg::{PanesMsg, Pick},
        scroll::{WheelInput, wheel_of},
    },
    frame::derive,
    search::prompt::msg::PromptKind,
};

impl App {
    /// Действие пользователя старого пути ввода (переход, выбор вкладки): отложенное закрытие
    /// окна отменяется.
    pub(crate) fn acted(&mut self) {
        if self.parts.guard.acted() {
            self.redraw();
        }
    }

    /// Уход с показанного места пишется в историю: переходы предпросмотра поиска по проекту и
    /// шаги поиска в файле в неё не попадают (поиск в файле записывает место, с которого
    /// начался).
    pub(crate) fn records(&self) -> bool {
        !self.parts.prompt.grepping() && !self.parts.prompt.asking(&[PromptKind::Find])
    }

    /// Пользователь выбрал вкладку `pick` (Ctrl+Tab, Ctrl+1/2, щелчок): отложенное закрытие
    /// окна отменяется.
    pub(crate) fn pick_tab(&mut self, pick: Pick) {
        self.acted();
        let record = self.records();
        self.send(PanesMsg::Switch { pick, record });
    }
}

impl App {
    /// Событие колеса или тачпада в строках при нынешнем масштабе.
    pub(crate) fn wheel(&self, delta: MouseScrollDelta, phase: TouchPhase) -> WheelInput {
        wheel_of(
            delta,
            phase,
            derive::line_px(&self.parts, screen(&self.surface)),
        )
    }
}
