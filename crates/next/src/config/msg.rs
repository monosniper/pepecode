use super::view::Language;

#[derive(Debug)]
pub enum ConfigMsg {
    /// Включить или выключить модуль языка.
    Flip(Language),
}
