use std::sync::Arc;

use pepe_core::diff::ExpandedLines;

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

/// Что развернули среди неизменённых строк файла запроса на слияние.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UnfoldedLinesView {
    /// Коммит прежнего текста, к которому относятся номера строк.
    pub base: String,
    pub lines: ExpandedLines,
}

/// `None` - сравнение в этом тексте не показано.
pub struct UnfoldedLines;

impl ViewType for UnfoldedLines {
    type Publisher = SinglePublisher<super::Changes>;
    type Id = std::path::PathBuf;
    type Value = Option<UnfoldedLinesView>;
}

/// Над текстом этого файла стоит шапка сравнения.
pub struct InlineHeader;

impl ViewType for InlineHeader {
    type Publisher = SinglePublisher<super::Changes>;
    type Id = std::path::PathBuf;
    type Value = ();
}

/// Высота шапки над текстом.
pub fn header_height(style: &pepe_ui::draw::UiStyle) -> usize {
    pepe_ui::draw::parts::DiffHeaderLayout::height_of(style)
}

/// Больше стольких новых файлов список изменений не перечисляет.
pub const MAX_UNTRACKED: usize = 2000;
