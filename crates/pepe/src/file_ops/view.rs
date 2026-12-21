use std::path::PathBuf;

use crate::exec::{
    ComponentId, SinglePublisher, ViewType,
    view::{AreaId, AreaRef},
};

/// Поле имени в строке дерева.
pub const NAME: AreaRef = AreaRef {
    component: ComponentId::FileOps,
    area: AreaId::NameField,
};

/// Поле имени: рисует его дерево в своей строке.
#[derive(Clone, Debug, PartialEq)]
pub struct NameFieldView {
    /// Каталог нового или переименовываемый путь.
    pub target: PathBuf,
    /// Новое: папка ли; `None` - переименование.
    pub new_is_folder: Option<bool>,
    pub text: String,
    /// Курсор и выделение, в символах.
    pub caret: Option<usize>,
    pub selection: Option<(usize, usize)>,
    /// Ошибка под полем.
    pub error: Option<String>,
}

pub struct NameField;

impl ViewType for NameField {
    type Publisher = SinglePublisher<super::FileOps>;
    type Id = ();
    type Value = NameFieldView;
}

/// Скопированное или вырезанное в дереве до вставки.
#[derive(Clone, Debug, PartialEq)]
pub struct FileClipboardView {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
}

pub struct FileClipboard;

impl ViewType for FileClipboard {
    type Publisher = SinglePublisher<super::FileOps>;
    type Id = ();
    type Value = FileClipboardView;
}
