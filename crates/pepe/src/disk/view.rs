use std::{path::PathBuf, time::Duration};

use crate::exec::{SinglePublisher, ViewType};

/// Сколько после записи файла его изменения считаются своими.
pub(crate) const OWN_CHANGE_PERIOD: Duration = Duration::from_secs(2);

/// Файл ждёт в очереди работ записи или пишется; значение - ревизия записываемого.
pub struct PendingWrite;

impl ViewType for PendingWrite {
    type Publisher = SinglePublisher<super::Disk>;
    type Id = PathBuf;
    type Value = u64;
}
