use std::sync::Arc;

use crate::{
    diffs::msg::ComparedFile,
    exec::{SinglePublisher, ViewType},
};

/// Изменённые файлы рабочей копии в том порядке, в котором они стоят во вкладке "Изменения".
pub struct ChangedFiles;

impl ViewType for ChangedFiles {
    type Publisher = SinglePublisher<super::Changes>;
    type Id = ();
    type Value = Arc<Vec<ComparedFile>>;
}
