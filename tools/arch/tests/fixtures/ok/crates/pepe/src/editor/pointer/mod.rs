//! Мышь.

pub(crate) mod msg;

mod dispatch;

pub(crate) struct Mouse {
    at: (f64, f64),
}
