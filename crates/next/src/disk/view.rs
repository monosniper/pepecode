use std::path::PathBuf;

use crate::exec::{Key, One};

/// Файл в полосе записи или пишется; значение - ревизия записываемого.
pub struct Writing;

impl Key for Writing {
    type Pub = One<super::Disk>;
    type Id = PathBuf;
    type Value = u64;
}
