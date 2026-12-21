use std::sync::Arc;

use pepe_ui::{draw::Area, picture::Picture};

use crate::exec::{
    ComponentId, SinglePublisher, ViewType,
    view::{AreaId, AreaRef},
};

pub const FRAME: AreaRef = AreaRef {
    component: ComponentId::Layout,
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

impl ViewType for Favicon {
    type Publisher = SinglePublisher<super::Layout>;
    type Id = ();
    type Value = FaviconView;
}

/// Края окна поверх всего.
pub const RESIZE_BORDER: AreaRef = AreaRef {
    component: ComponentId::Layout,
    area: AreaId::ResizeBorder,
};
/// Подсказка места под указателем.
pub const LABEL: AreaRef = AreaRef {
    component: ComponentId::Layout,
    area: AreaId::Tooltip,
};

/// Как поделено окно.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitView {
    /// Ширина панели файлов до масштабирования; ноль - её нет.
    pub panel: f32,
    /// Доля левой из двух панелей редактора.
    pub left_share: f32,
}

pub struct Split;

impl ViewType for Split {
    type Publisher = SinglePublisher<super::Layout>;
    type Id = ();
    type Value = SplitView;
}

/// Части окна между заголовком и строкой статуса; чего нет - нулевой ширины.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WindowLayoutView {
    pub panel: Area,
    /// Полоска спрятанной панели файлов.
    pub rail: Area,
    /// Левая и правая панели редактора.
    pub columns: [Area; 2],
    /// Зазор за панелью файлов и зазор между панелями редактора: за них тянут границы.
    pub dividers: [Option<Area>; 2],
}

pub struct WindowLayout;

impl ViewType for WindowLayout {
    type Publisher = SinglePublisher<super::Layout>;
    type Id = ();
    type Value = WindowLayoutView;
}

/// Рама вокруг островов: углы листов поверх текста.
pub const PANE_CORNERS: AreaRef = AreaRef {
    component: ComponentId::Layout,
    area: AreaId::PaneCorners,
};
/// Строка ввода над редактором.
pub const PROMPT: AreaRef = AreaRef {
    component: ComponentId::Search,
    area: AreaId::InputLine,
};

/// Точка окна под кнопкой проекта в заголовке: там встаёт меню проекта.
pub fn project_menu_point(seen: &crate::exec::ViewReader) -> Option<crate::exec::view::Point> {
    super::project_menu_point(seen)
}
