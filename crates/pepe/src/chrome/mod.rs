//! Обвязка окна: всплывающий список и окошки (`popup`), виды окошек (`modal`), нехватка программ, кнопки-переключатели, строка статуса, настройки, стартовый экран, фоновая работа.

pub(crate) mod busy;
mod commands;
pub(crate) mod keys_commands;
pub(crate) mod menu;
pub(crate) mod modal;
pub(crate) mod msg;
pub(crate) mod need;
pub(crate) mod notice;
pub(crate) mod popup;
pub(crate) mod setting_change;
pub(crate) mod settings_dialog;
mod setup_commands;
mod state;
pub(crate) mod status;
pub(crate) mod toggle_buttons;

pub(crate) use state::Chrome;
