use std::path::PathBuf;

use pepe_lib::session::places::Placement;

use crate::exec::{
    ComponentId, SinglePublisher, ViewType,
    view::{AreaId, AreaRef},
};

/// Стартовый экран: на месте редактора, пока нет ни проекта, ни открытых файлов.
pub const WELCOME: AreaRef = AreaRef {
    component: ComponentId::Session,
    area: AreaId::Welcome,
};

/// Недавние проекты и выбранная строка стартового экрана: ноль - "Открыть папку".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecentView {
    /// Каталог и его подпись.
    pub recent: Vec<(PathBuf, String)>,
    pub picked: usize,
}

pub struct RecentProjects;

impl ViewType for RecentProjects {
    type Publisher = SinglePublisher<super::Session>;
    type Id = ();
    type Value = RecentView;
}

/// Место закрытого файла: с ним файл и открывается.
pub struct ClosedFilePlacement;

impl ViewType for ClosedFilePlacement {
    type Publisher = SinglePublisher<super::Session>;
    type Id = PathBuf;
    type Value = Placement;
}
