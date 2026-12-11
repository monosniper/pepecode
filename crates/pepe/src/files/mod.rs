//! Файлы: запись на диск, кодировка, панель файлов, создание, перенос, удаление, отмена действий с файлами, изменения на диске.

pub(crate) mod commands;
pub(crate) mod disk_changes;
pub(crate) mod encodings;
pub(crate) mod file_moves;
pub(crate) mod file_ops;
pub(crate) mod file_undo;
pub(crate) mod files_panel;
pub(crate) mod msg;
pub(crate) mod panel_view;
pub(crate) mod save;
pub(crate) mod save_and_close;
mod state;
pub(crate) mod tree_keys;

pub(crate) use state::{FileOps, Files};
