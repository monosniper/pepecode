use std::sync::Arc;

use pepe_ui::draw::parts::KeysView;

use crate::{
    exec::{
        ComponentId, SinglePublisher, ViewType,
        view::{AreaId, AreaKey},
    },
    widget::floating::FloatingWindowView,
};

pub const SCREEN: AreaKey = AreaKey {
    component: ComponentId::SettingsScreen,
    area: AreaId::Settings,
};

/// Состояние экрана настроек: `selected` - раздел и строка, `gitlab` - набранное в поле узла, пока
/// его правят, `keys_search` - поиск вкладки "Клавиши".
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsStateView {
    pub selected: (usize, usize),
    pub gitlab: Option<String>,
    pub keys_search: String,
}

/// Место и размер экрана настроек; пока его не трогали, вида нет.
pub struct SettingsWindow;

impl ViewType for SettingsWindow {
    type Publisher = SinglePublisher<super::SettingsScreen>;
    type Id = ();
    type Value = FloatingWindowView;
}

/// Содержимое вкладки "Клавиши" открытого экрана; `None` - открыт другой раздел. От места и размера
/// экрана не зависит.
pub struct SettingsKeys;

impl ViewType for SettingsKeys {
    type Publisher = SinglePublisher<super::SettingsScreen>;
    type Id = ();
    type Value = Option<Arc<KeysView>>;
}

/// Открытый экран настроек.
pub struct SettingsState;

impl ViewType for SettingsState {
    type Publisher = SinglePublisher<super::SettingsScreen>;
    type Id = ();
    type Value = SettingsStateView;
}
