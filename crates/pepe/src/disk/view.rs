use std::path::PathBuf;

use crate::exec::{SinglePublisher, ViewType};

/// Файл пишется или ждёт записи в очереди; значение - ревизия записываемого текста.
pub struct PendingWrite;

impl ViewType for PendingWrite {
    type Publisher = SinglePublisher<super::Disk>;
    type Id = PathBuf;
    type Value = u64;
}
