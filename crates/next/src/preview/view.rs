use std::path::PathBuf;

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
