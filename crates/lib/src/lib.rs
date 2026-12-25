//! Часть редактора, которая не знает о компонентах и окне: работа с системой, языки и подсветка,
//! переходы, git, языковые серверы, поиск, файлы, просмотр картинок и документов, версии редактора.

#[macro_use]
pub mod infra;

pub mod chat;
pub mod config;
pub mod diag;
pub mod editor;
pub mod files;
pub mod format;
pub mod hints;
pub mod keymap;
pub mod lang;
pub mod lsp;
pub mod nav;
pub mod platform;
pub mod popup;
pub mod search;
pub mod session;
pub mod updates;
pub mod vcs;
pub mod viewers;

use pepe_ui::{markdown, text, theme};
