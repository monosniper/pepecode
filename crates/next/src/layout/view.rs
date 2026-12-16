use std::sync::Arc;

use pepe_ui::picture::Picture;

use crate::exec::{
    Key, One, Part,
    view::{AreaId, AreaRef},
};

pub const FRAME: AreaRef = AreaRef {
    part: Part::Layout,
    area: AreaId::Frame,
};
/// Значок приложения; сравнивается по адресу.
#[derive(Clone, Debug)]
pub struct FaviconView(pub Arc<Picture>);

impl PartialEq for FaviconView {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

pub struct Favicon;

impl Key for Favicon {
    type Pub = One<super::Layout>;
    type Id = ();
    type Value = FaviconView;
}

/// Края окна поверх всего.
pub const RIM: AreaRef = AreaRef {
    part: Part::Layout,
    area: AreaId::Rim,
};
/// Подсказка места под указателем.
pub const LABEL: AreaRef = AreaRef {
    part: Part::Layout,
    area: AreaId::Label,
};

/// Как поделено окно.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitView {
    /// Ширина панели файлов до масштабирования.
    pub panel: f32,
}

pub struct Split;

impl Key for Split {
    type Pub = One<super::Layout>;
    type Id = ();
    type Value = SplitView;
}

/// Рама вокруг островов: углы листов поверх текста.
pub const EDGES: AreaRef = AreaRef {
    part: Part::Layout,
    area: AreaId::Edges,
};
/// Строка ввода над редактором.
pub const PROMPT: AreaRef = AreaRef {
    part: Part::Search,
    area: AreaId::Prompt,
};
