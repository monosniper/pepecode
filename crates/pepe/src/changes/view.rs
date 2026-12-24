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

/// Файлы, которые изменились с точки; ключ - её коммит.
pub struct FilesSincePoint;

impl ViewType for FilesSincePoint {
    type Publisher = SinglePublisher<super::Changes>;
    type Id = String;
    type Value = Arc<Vec<ComparedFile>>;
}
