use std::path::PathBuf;

use crate::{
    exec::{Key, One},
    world::DiskStamp,
};

/// Отметка файла на диске, с которой его текст прочитан или записан; `None` - файла нет.
pub struct Stamp;

impl Key for Stamp {
    type Pub = One<super::Disk>;
    type Id = PathBuf;
    type Value = Option<DiskStamp>;
}

/// Счётчик чужих перемен под корнем.
pub struct Changes;

impl Key for Changes {
    type Pub = One<super::Disk>;
    type Id = PathBuf;
    type Value = u64;
}
