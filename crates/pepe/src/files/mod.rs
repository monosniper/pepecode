//! Файлы: панель файлов (компонент `Files`), действия с файлами дерева и их отмена (`FileOps`,
//! `file_ops`), открытые файлы против диска - запись, кодировка, изменения на диске (`Disk`, `disk`).

pub(crate) mod commands;
pub(crate) mod disk;
pub(crate) mod file_moves;
pub(crate) mod file_ops;
pub(crate) mod file_undo;
pub(crate) mod files_panel;
pub(crate) mod msg;
pub(crate) mod panel_view;
pub(crate) mod save_and_close;
mod state;
pub(crate) mod tree_keys;

pub(crate) use state::Files;
