use std::path::PathBuf;

use pepe_ui::paint::Island;

use crate::exec::{
    Key, One, Part,
    view::{AreaId, AreaRef, Rect},
};

/// Область текста файла `path`.
pub fn text_area(path: PathBuf) -> AreaRef {
    AreaRef::new(Part::Texts, AreaId::Text(path))
}

/// Полоса вкладок левой или правой (`right`) панели.
pub const fn strip(right: bool) -> AreaRef {
    AreaRef {
        part: Part::Panes,
        area: AreaId::Strip { right },
    }
}

/// Показанное в левой и правой панели.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownView {
    pub shown: [Option<PathBuf>; 2],
    pub right: bool,
}

impl ShownView {
    /// Файл активной панели.
    pub fn active(&self) -> Option<&PathBuf> {
        self.shown[usize::from(self.right)].as_ref()
    }
}

pub struct Shown;

impl Key for Shown {
    type Pub = One<super::Panes>;
    type Id = ();
    type Value = ShownView;
}

/// Вкладки панелей по порядку и верхний видимый ряд каждой полосы.
#[derive(Clone, Debug, PartialEq)]
pub struct TabsView {
    pub rows: [Vec<PathBuf>; 2],
    pub tops: [usize; 2],
}

pub struct Tabs;

impl Key for Tabs {
    type Pub = One<super::Panes>;
    type Id = ();
    type Value = TabsView;
}

/// Острова левой и правой панели: полоса вкладок, лист, текст; правого нет, пока в нём ничего не
/// показано.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IslandsView(pub [Option<Island>; 2]);

impl IslandsView {
    /// Листы островов.
    pub fn sheets(&self) -> impl Iterator<Item = pepe_ui::draw::Area> {
        self.0.into_iter().flatten().map(|island| island.sheet)
    }
}

pub struct Islands;

impl Key for Islands {
    type Pub = One<super::Panes>;
    type Id = ();
    type Value = IslandsView;
}

/// Место новой панели, если протягиваемую вкладку бросят сейчас.
pub struct Landing;

impl Key for Landing {
    type Pub = One<super::Panes>;
    type Id = ();
    type Value = Option<Rect>;
}
