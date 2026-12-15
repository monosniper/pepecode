//! Чтение `Config` кадром, маршрутизатором старого пути и тестами.

use std::sync::Arc;

use super::Config;
use pepe_lib::config::settings::Settings;

impl Config {
    /// Настройки, которые действуют.
    pub(crate) fn settings(&self) -> &Arc<Settings> {
        &self.settings
    }
}
