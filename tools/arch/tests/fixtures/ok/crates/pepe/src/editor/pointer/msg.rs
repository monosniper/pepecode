//! Сообщения Mouse.

#[derive(Debug)]
pub(crate) enum MouseMsg {
    Press { at: (f64, f64) },
}
