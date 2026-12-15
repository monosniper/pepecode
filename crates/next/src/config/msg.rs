use pepe_lib::config::settings::Settings;

use super::view::Language;

#[derive(Debug)]
pub enum ConfigMsg {
    /// Включить или выключить модуль языка.
    Flip(Language),
    /// Прочитанные настройки.
    Settings(Box<Settings>),
}
