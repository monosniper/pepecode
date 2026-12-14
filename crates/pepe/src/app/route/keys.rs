//! Старый путь строк таблицы клавиш (`keymap/dispatch.rs`): слои, чьи владельцы ещё без
//! сообщений.

use pepe_ui::keys::Act;

use crate::{
    app::{App, Layer, Layers},
    keymap::msg::{KeymapMsg, Press},
};

impl App {
    /// Строка таблицы клавиш старым путём: слой `layer` (`None` - сочетания окна). Нажатие, которое
    /// слою не нужно, уходит слоям под ним `below`.
    pub(crate) fn keyed(&mut self, layer: Option<Layer>, press: Press, below: Layers) {
        let taken = match layer {
            None => self.global_key(&press),
            // мост: Т15в
            Some(Layer::Setup) => self.setup_key(&press),
            // мост: Т14в
            Some(Layer::Welcome) => self.welcome_key(&press),
            Some(_) => true,
        };
        if !taken {
            let press = Press { act: None, ..press };
            self.send(KeymapMsg::Key {
                press,
                layers: below,
            });
        }
    }

    /// Сочетания окна старым путём.
    fn global_key(&mut self, press: &Press) -> bool {
        match press.act {
            // мост: Т15в
            Some(Act::SettingsOpen) => self.setup_shortcut(false),
            Some(Act::SettingsConnections) => self.setup_shortcut(true),
            _ => {}
        }

        true
    }
}
