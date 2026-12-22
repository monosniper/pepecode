use std::{path::PathBuf, time::Duration};

use crate::exec::{SinglePublisher, ViewType};

/// Сколько времени после записи файла изменения в нём считаются нашими.
pub(crate) const OWN_CHANGE_PERIOD: Duration = Duration::from_secs(2);

/// Файл пишется или ждёт записи в очереди; значение - ревизия записываемого текста.
pub struct PendingWrite;

impl ViewType for PendingWrite {
    type Publisher = SinglePublisher<super::Disk>;
    type Id = PathBuf;
    type Value = u64;
}
