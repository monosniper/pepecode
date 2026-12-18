use std::path::PathBuf;

use pepe_lib::session::places::Placement;

use crate::exec::{Key, One};

/// Место закрытого файла: с ним файл и открывается.
pub struct Closed;

impl Key for Closed {
    type Pub = One<super::Session>;
    type Id = PathBuf;
    type Value = Placement;
}
