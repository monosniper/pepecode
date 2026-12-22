use std::sync::Arc;

use pepe_ui::{draw::PixelRect, picture::Picture};

use crate::exec::{
    ComponentId, SinglePublisher, ViewType,
    view::{AreaId, AreaKey},
};

/// Ширина панели файлов до масштабирования: начальная (она же после двойного щелчка по границе) и
/// наименьшая.
pub(crate) const DEFAULT_PANEL_WIDTH: f32 = 272.0;
pub(crate) const MIN_PANEL_WIDTH: f32 = 120.0;

/// Доля левой панели редактора после двойного щелчка по границе и наименьшая доля любой из двух.
pub(super) const DEFAULT_LEFT_SHARE: f32 = 0.5;
pub(crate) const MIN_LEFT_SHARE: f32 = 0.15;

pub(crate) const RESIZE_BORDER_WIDTH: f32 = 5.0;

pub const WINDOW_BACKGROUND: AreaKey = AreaKey {
    component: ComponentId::Layout,
    area: AreaId::WindowBackground,
};
/// Значок приложения. Сравнивается по адресу, а не по точкам.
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

pub const RESIZE_BORDER: AreaKey = AreaKey {
    component: ComponentId::Layout,
    area: AreaId::ResizeBorder,
};
pub const TOOLTIP: AreaKey = AreaKey {
    component: ComponentId::Layout,
    area: AreaId::Tooltip,
};

/// Как ширина окна поделена между панелями.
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

/// Части окна между заголовком и строкой статуса. У той, которой нет, нулевая ширина.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WindowLayoutView {
    pub panel: PixelRect,
    pub collapsed_panel: PixelRect,
    /// Левая и правая панели редактора.
    pub columns: [PixelRect; 2],
    /// Зазор за панелью файлов и зазор между панелями редактора. За них тянут границы.
    pub dividers: [Option<PixelRect>; 2],
}

pub struct WindowLayout;

impl ViewType for WindowLayout {
    type Publisher = SinglePublisher<super::Layout>;
    type Id = ();
    type Value = WindowLayoutView;
}

/// Скруглённые углы страниц, которые рисуются поверх текста.
pub const PANE_CORNERS: AreaKey = AreaKey {
    component: ComponentId::Layout,
    area: AreaId::PaneCorners,
};
/// Точка окна под кнопкой проекта в заголовке: там открывается меню проекта.
pub fn project_menu_point(views: &crate::exec::ViewReader) -> Option<crate::exec::view::Point> {
    super::project_menu_point(views)
}
