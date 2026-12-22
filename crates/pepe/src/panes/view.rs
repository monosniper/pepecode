use std::path::PathBuf;

use pepe_ui::draw::layout::PaneParts;

use crate::exec::{
    ComponentId, SinglePublisher, ViewReader, ViewType,
    view::{AreaId, AreaKey, Rect},
};

/// Область текста файла `path`.
pub fn text_area(path: PathBuf) -> AreaKey {
    AreaKey::new(ComponentId::Texts, AreaId::Text(path))
}

/// Полоса вкладок левой или правой (`right`) панели.
pub const fn tab_bar_area(right: bool) -> AreaKey {
    AreaKey {
        component: ComponentId::Panes,
        area: AreaId::TabBar { right },
    }
}

/// Какой файл показан в левой и в правой панели и какая панель активна.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownFilesView {
    pub shown: [Option<PathBuf>; 2],
    pub right_active: bool,
}

impl ShownFilesView {
    /// Файл активной панели.
    pub fn active(&self) -> Option<&PathBuf> {
        self.shown[usize::from(self.right_active)].as_ref()
    }
}

pub struct ShownFiles;

impl ViewType for ShownFiles {
    type Publisher = SinglePublisher<super::Panes>;
    type Id = ();
    type Value = ShownFilesView;
}

/// Вкладки панелей по порядку и верхний видимый ряд каждой полосы.
#[derive(Clone, Debug, PartialEq)]
pub struct TabsView {
    pub tabs: [Vec<PathBuf>; 2],
    pub first_visible_rows: [usize; 2],
}

pub struct Tabs;

impl ViewType for Tabs {
    type Publisher = SinglePublisher<super::Panes>;
    type Id = ();
    type Value = TabsView;
}

/// Из каких частей состоят левая и правая панель: полоса вкладок, страница, текст. Правой нет, пока
/// в ней ничего не показано. Второе поле - место предпросмотра справа от текста активной панели и
/// зазор между ними.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaneRectsView(
    pub [Option<PaneParts>; 2],
    pub Option<(pepe_ui::draw::PixelRect, usize)>,
);

impl PaneRectsView {
    pub fn pages(&self) -> impl Iterator<Item = pepe_ui::draw::PixelRect> {
        self.0.into_iter().flatten().map(|pane| pane.page)
    }
}

pub struct PaneRects;

/// Место текста активной панели.
pub fn active_text_area(views: &ViewReader) -> pepe_ui::draw::PixelRect {
    let right = views
        .read::<ShownFiles>(&())
        .is_some_and(|shown| shown.right_active);
    let panes = views.read::<PaneRects>(&());
    let active_pane = panes.and_then(|it| it.0[usize::from(right)]);

    active_pane.map_or(Default::default(), |active_pane| active_pane.text)
}

impl ViewType for PaneRects {
    type Publisher = SinglePublisher<super::Panes>;
    type Id = ();
    type Value = PaneRectsView;
}

/// Место, которое займёт новая панель, если отпустить перетаскиваемую вкладку сейчас.
pub struct NewPanePreview;

impl ViewType for NewPanePreview {
    type Publisher = SinglePublisher<super::Panes>;
    type Id = ();
    type Value = Option<Rect>;
}
