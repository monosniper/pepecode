use std::path::PathBuf;

use pepe_ui::draw::base::{MarkdownSpot, Zoom};

use crate::exec::{
    Key, One, Part,
    input::K,
    view::{AreaId, AreaRef},
};

/// Область предпросмотра файла `path`.
pub fn preview_area(path: PathBuf) -> AreaRef {
    AreaRef::new(Part::Preview, AreaId::Preview(path))
}

/// Действия предпросмотра Markdown, в котором щёлкнули: копия выделенного.
pub const ACTS: &[K] = &[K::EditCopy];

/// Предпросмотр справа от показанного текста активной панели.
#[derive(Clone, Debug, PartialEq)]
pub struct AsideView {
    pub path: PathBuf,
    /// Доля места текста под предпросмотром.
    pub share: f32,
    /// Отдельным островом: таблица.
    pub apart: bool,
}

/// Предпросмотр справа; `None` - его нет: выключен, у показанного файла его не бывает или
/// открыто окошко поиска по проекту.
pub struct Aside;

impl Key for Aside {
    type Pub = One<super::Preview>;
    type Id = ();
    type Value = Option<AsideView>;
}

/// Готовое в предпросмотре текста: ревизия разобранного и масштаб SVG (`None` - вписана).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreviewedView {
    pub revision: Option<u64>,
    pub zoom: Option<Zoom>,
}

pub struct Previewed;

impl Key for Previewed {
    type Pub = One<super::Preview>;
    type Id = PathBuf;
    type Value = PreviewedView;
}

/// Выделенное в предпросмотре: файл, начало и конец.
pub struct Chosen;

impl Key for Chosen {
    type Pub = One<super::Preview>;
    type Id = ();
    type Value = Option<(PathBuf, MarkdownSpot, MarkdownSpot)>;
}
