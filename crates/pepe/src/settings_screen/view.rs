use crate::exec::{
    ComponentId, SinglePublisher, ViewType,
    view::{AreaId, AreaKey},
};

/// Экран настроек.
pub const SCREEN: AreaKey = AreaKey {
    component: ComponentId::SettingsScreen,
    area: AreaId::Settings,
};

/// Экран настроек: раздел и выбранная строка, набранное в поле узла GitLab, пока его правят, и
/// в поиске вкладки "Клавиши".
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsStateView {
    pub selected: (usize, usize),
    pub gitlab: Option<String>,
    pub keys_search: String,
}

/// Сдвиг экрана настроек от места посреди окна; пока его не двигали, вида нет.
pub struct SettingsOffset;

impl ViewType for SettingsOffset {
    type Publisher = SinglePublisher<super::SettingsScreen>;
    type Id = ();
    type Value = (f32, f32);
}

/// Открытый экран настроек.
pub struct SettingsState;

impl ViewType for SettingsState {
    type Publisher = SinglePublisher<super::SettingsScreen>;
    type Id = ();
    type Value = SettingsStateView;
}
