//! Сообщения Keymap.

use pepe_ui::keys::Act;

#[derive(Debug)]
pub(crate) enum KeymapMsg {
    Key { code: u32 },
    Act { act: Act },
}
