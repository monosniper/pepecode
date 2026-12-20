//! Чистая часть редактора: всё, что не знает компонентов и окна, - система, обвязка, язык, переходы, git,
//! серверы, поиск, файлы, декодеры.

#[macro_use]
pub mod infra;

pub mod chat;
pub mod config;
pub mod diag;
pub mod editor;
pub mod files;
pub mod hints;
pub mod keymap;
pub mod lang;
pub mod lsp;
pub mod nav;
pub mod platform;
pub mod popup;
pub mod search;
pub mod session;
pub mod vcs;
pub mod viewers;

use pepe_ui::{draw::base, markdown, text, theme};
