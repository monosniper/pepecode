use std::sync::Arc;

use pepe_ui::{draw::Area, picture::Picture};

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
    /// Ширина панели файлов до масштабирования; ноль - её нет.
    pub panel: f32,
    /// Доля левой из двух панелей редактора.
    pub share: f32,
}

pub struct Split;

impl Key for Split {
    type Pub = One<super::Layout>;
    type Id = ();
    type Value = SplitView;
}

/// Части окна между заголовком и строкой статуса; чего нет - нулевой ширины.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RoomsView {
    pub panel: Area,
    /// Полоска спрятанной панели файлов.
    pub rail: Area,
    /// Левая и правая панели редактора.
    pub columns: [Area; 2],
    /// Зазор за панелью файлов и зазор между панелями редактора: за них тянут границы.
    pub gaps: [Option<Area>; 2],
}

pub struct Rooms;

impl Key for Rooms {
    type Pub = One<super::Layout>;
    type Id = ();
    type Value = RoomsView;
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

/// Точка окна под кнопкой проекта в заголовке: там встаёт меню проекта.
pub fn under_project(seen: &crate::exec::Seen) -> Option<crate::exec::view::Point> {
    super::under_project(seen)
}
