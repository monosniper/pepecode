use crate::exec::{
    ComponentId, SinglePublisher, ViewType,
    view::{AreaId, AreaRef},
};

/// Экран настроек.
pub const SCREEN: AreaRef = AreaRef {
    component: ComponentId::SettingsScreen,
    area: AreaId::Settings,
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
pub struct SettingsState;

impl ViewType for SettingsState {
    type Publisher = SinglePublisher<super::Setup>;
    type Id = ();
    type Value = ScreenView;
}
