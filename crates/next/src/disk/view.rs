use std::path::PathBuf;

use crate::exec::{Key, One};

/// Файл в полосе записи или пишется; кончилась последняя запись - экземпляра нет.
pub struct Writing;

impl Key for Writing {
    type Pub = One<super::Disk>;
    type Id = PathBuf;
    type Value = ();
}
