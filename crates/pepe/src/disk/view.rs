use std::path::PathBuf;

use crate::exec::{SinglePublisher, ViewType};

/// Файл ждёт в очереди работ записи или пишется; значение - ревизия записываемого.
pub struct PendingWrite;

impl ViewType for PendingWrite {
    type Publisher = SinglePublisher<super::Disk>;
    type Id = PathBuf;
    type Value = u64;
}
