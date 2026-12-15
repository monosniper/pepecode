//! Редактор: панели, вкладки, клавиши, мышь и прокрутка, команды, поле ввода, раскладка и кадр, переходы.

pub(crate) mod blink;
pub(crate) mod board;
pub(crate) mod commands;
pub(crate) mod input_field;
pub(crate) mod jump;
pub(crate) mod keys;
pub(crate) mod panes;
pub(crate) mod pointer;
pub(crate) mod tabs;
pub(crate) mod texts;

pub(crate) use panes::Panes;
pub(crate) use pepe_lib::editor::scroll;
pub(crate) use texts::Texts;
