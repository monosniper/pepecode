//! Старый путь строк таблицы клавиш (`keymap/dispatch.rs`): слои, чьи владельцы ещё без
//! сообщений.

use crate::{
    app::{App, Layer, Layers},
    keymap::msg::{KeymapMsg, Press},
};

impl App {
    /// Строка таблицы клавиш старым путём: слой `layer` (`None` - сочетания окна). Нажатие, которое
    /// слою не нужно, уходит слоям под ним `below`.
    pub(crate) fn keyed(&mut self, layer: Option<Layer>, press: Press, below: Layers) {
        let taken = match layer {
            // мост: Т14в
            Some(Layer::Welcome) => self.welcome_key(&press),
            _ => true,
        };
        if !taken {
            let press = Press { act: None, ..press };
            self.send(KeymapMsg::Key {
                press,
                layers: below,
            });
        }
    }
}
