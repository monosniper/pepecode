use std::path::PathBuf;

use pepe_lib::session::places::Placement;

use crate::exec::{
    Key, One, Part,
    view::{AreaId, AreaRef},
};

/// Стартовый экран: на месте редактора, пока нет ни проекта, ни открытых файлов.
pub const WELCOME: AreaRef = AreaRef {
    part: Part::Session,
    area: AreaId::Welcome,
};

/// Недавние проекты и выбранная строка стартового экрана: ноль - "Открыть папку".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecentView {
    /// Каталог и его подпись.
    pub recent: Vec<(PathBuf, String)>,
    pub picked: usize,
}

pub struct Recent;

impl Key for Recent {
    type Pub = One<super::Session>;
    type Id = ();
    type Value = RecentView;
}

/// Место закрытого файла: с ним файл и открывается.
pub struct Closed;

impl Key for Closed {
    type Pub = One<super::Session>;
    type Id = PathBuf;
    type Value = Placement;
}
