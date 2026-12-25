use std::path::PathBuf;

use crate::exec::{
    ComponentId, SinglePublisher, ViewType,
    view::{AreaId, AreaKey},
};

/// Поле имени в строке дерева.
pub const NAME: AreaKey = AreaKey {
    component: ComponentId::FileOps,
    area: AreaId::NameField,
};

/// Поле имени; рисует его дерево в своей строке.
#[derive(Clone, Debug, PartialEq)]
pub struct NameFieldView {
    /// Каталог, в котором создают новое, либо переименовываемый путь.
    pub target: PathBuf,
    /// Создают директорию (`true`) или файл (`false`); `None` - переименовывают.
    pub new_is_folder: Option<bool>,
    pub text: String,
    /// Курсор и выделение, в символах.
    pub caret: Option<usize>,
    pub selection: Option<(usize, usize)>,
    /// Неподтверждённый текст IME.
    pub preedit: Option<(usize, usize)>,
    /// Ошибка под полем.
    pub error: Option<String>,
}

pub struct NameField;

impl ViewType for NameField {
    type Publisher = SinglePublisher<super::FileOps>;
    type Id = ();
    type Value = NameFieldView;
}

/// Файлы, скопированные или вырезанные в дереве, до вставки.
#[derive(Clone, Debug, PartialEq)]
pub struct FileClipboardView {
    pub paths: Vec<PathBuf>,
    pub is_cut: bool,
}

pub struct FileClipboard;

impl ViewType for FileClipboard {
    type Publisher = SinglePublisher<super::FileOps>;
    type Id = ();
    type Value = FileClipboardView;
}
