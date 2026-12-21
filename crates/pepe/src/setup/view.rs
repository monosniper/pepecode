use crate::exec::{
    Key, One, Part,
    view::{AreaId, AreaRef},
};

/// Экран настроек.
pub const SCREEN: AreaRef = AreaRef {
    part: Part::Setup,
    area: AreaId::Setup,
};

/// Экран настроек: раздел и выбранная строка, набранное в поле узла GitLab, пока его правят, и
/// в поиске вкладки "Клавиши".
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenView {
    pub at: (usize, usize),
    pub gitlab: Option<String>,
    pub keys: String,
}

/// Открытый экран настроек.
pub struct Screen;

impl Key for Screen {
    type Pub = One<super::Setup>;
    type Id = ();
    type Value = ScreenView;
}
