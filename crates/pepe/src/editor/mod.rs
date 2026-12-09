//! Редактор: панели, вкладки, клавиши, мышь и прокрутка, команды, поле ввода, раскладка и кадр, переходы.

pub(crate) mod commands;
pub(crate) mod frame;
pub(crate) mod input_field;
pub(crate) mod jump;
pub(crate) mod keys;
pub(crate) mod layout;
pub(crate) mod panes;
pub(crate) mod pointer;
pub(crate) mod scroll;
mod state;
pub(crate) mod tabs;
pub(crate) mod text_analysis;

pub(crate) use state::{Resumed, Tabs};
