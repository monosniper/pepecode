use pepe_lib::config::settings::Settings;

use super::view::Language;

#[derive(Debug)]
pub enum ConfigMsg {
    /// Включить или выключить модуль языка.
    Flip(Language),
    /// Размер кода: на столько пунктов, `None` - как у интерфейса.
    CodeSize { step: Option<i32> },
    /// Прочитанные настройки.
    Settings(Box<Settings>),
}
