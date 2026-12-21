use std::path::PathBuf;

use pepe_ui::draw::layout::PaneAreas;

use crate::exec::{
    ComponentId, SinglePublisher, ViewReader, ViewType,
    view::{AreaId, AreaRef, Rect},
};

/// Область текста файла `path`.
pub fn text_area(path: PathBuf) -> AreaRef {
    AreaRef::new(ComponentId::Texts, AreaId::Text(path))
}

/// Полоса вкладок левой или правой (`right`) панели.
pub const fn tab_bar_area(right: bool) -> AreaRef {
    AreaRef {
        component: ComponentId::Panes,
        area: AreaId::TabBar { right },
    }
}

/// Показанное в левой и правой панели.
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
    pub rows: [Vec<PathBuf>; 2],
    pub first_visible_rows: [usize; 2],
}

pub struct Tabs;

impl ViewType for Tabs {
    type Publisher = SinglePublisher<super::Panes>;
    type Id = ();
    type Value = TabsView;
}

/// Острова левой и правой панели: полоса вкладок, лист, текст; правого нет, пока в нём ничего не
/// показано. Второе - место предпросмотра справа от текста активной панели и зазор перед ним в
/// этом месте.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaneRectsView(
    pub [Option<PaneAreas>; 2],
    pub Option<(pepe_ui::draw::Area, usize)>,
);

impl PaneRectsView {
    /// Листы островов.
    pub fn pages(&self) -> impl Iterator<Item = pepe_ui::draw::Area> {
        self.0.into_iter().flatten().map(|island| island.sheet)
    }
}

pub struct PaneRects;

/// Место текста активной панели.
pub fn active_text_area(seen: &ViewReader) -> pepe_ui::draw::Area {
    let right = seen
        .read::<ShownFiles>(&())
        .is_some_and(|shown| shown.right_active);
    let islands = seen.read::<PaneRects>(&());
    let island = islands.and_then(|it| it.0[usize::from(right)]);

    island.map_or(Default::default(), |island| island.text)
}

impl ViewType for PaneRects {
    type Publisher = SinglePublisher<super::Panes>;
    type Id = ();
    type Value = PaneRectsView;
}

/// Место новой панели, если протягиваемую вкладку бросят сейчас.
pub struct NewPanePreview;

impl ViewType for NewPanePreview {
    type Publisher = SinglePublisher<super::Panes>;
    type Id = ();
    type Value = Option<Rect>;
}
