//! Маршрутизация к вкладкам: файл настроек вкладкой, нажатие в полосе вкладок.

use std::path::Path;

use crate::{
    app::App,
    config::msg::ConfigMsg,
    editor::panes::msg::{Closing, Keys, PanesMsg, Pick},
    paint,
};

impl App {
    /// Файл настроек вкладкой; если его нет, он создаётся с образцом.
    pub(crate) fn open_settings(&mut self) {
        self.send(ConfigMsg::OpenFile);
    }

    /// Нажатие в полосе вкладок: вкладка показывается, нажатие на её знак закрытия закрывает её.
    pub(crate) fn tab(&mut self) {
        match self.parts.mouse.tab_hit() {
            Some((index, true)) => {
                self.send(PanesMsg::Focus(Keys::Editor));
                if let Some(path) = self.parts.panes.get(index).map(Path::to_owned) {
                    self.send(PanesMsg::Close(Closing::Tab(path)));
                }
            }
            Some((index, false)) => {
                let at = (self.parts.mouse.window().x, self.parts.mouse.window().y);
                // Призрак идёт от места вкладки при нажатии.
                let spot = (self.painter.hits())
                    .find(paint::Target::Tab(index, false))
                    .map_or((at.0 as f32, at.1 as f32), |hit| {
                        (hit.rect.left, hit.rect.top as f32)
                    });
                if let Some(path) = self.parts.panes.get(index).map(Path::to_owned) {
                    self.pick_tab(Pick::Path(path));
                }
                self.parts.mouse.press_tab(at, spot);
            }
            None => self.send(PanesMsg::Focus(Keys::Editor)),
        }
    }
}
