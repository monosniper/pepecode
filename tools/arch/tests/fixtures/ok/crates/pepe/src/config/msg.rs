//! Сообщения Config.

#[derive(Debug)]
pub(crate) struct SettingsDiff {
    pub(crate) checks: bool,
    pub(crate) inlays: bool,
    pub(crate) languages: bool,
    pub(crate) servers: bool,
    pub(crate) theme: bool,
    pub(crate) keymap: bool,
    pub(crate) zoom: bool,
    pub(crate) code_zoom: bool,
}
