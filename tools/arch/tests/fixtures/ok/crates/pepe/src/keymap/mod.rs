//! Клавиши.

pub(crate) mod msg;

mod dispatch;

pub(crate) struct Keymap {
    held: Vec<u32>,
}
