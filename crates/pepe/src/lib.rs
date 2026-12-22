//! Редактор: исполнитель, система и компоненты.

// Макрос `log!`.
#[macro_use]
extern crate pepe_lib;

pub mod claude_chats;
pub mod completion;
pub mod config;
pub mod diag;
pub mod disk;
pub mod exec;
pub mod file_ops;
pub mod files;
pub mod highlighting;
pub mod hints;
pub mod history;
pub mod layout;
pub mod nav;
pub mod panes;
pub mod popup;
pub mod preview;
mod registry;
pub mod requirements;
pub mod search;
pub mod servers;
pub mod session;
pub mod settings_screen;
pub mod status;
pub mod texts;
pub mod unsaved_changes;
pub mod vcs;
pub mod viewers;
pub mod widget;

// Инструмент замеров: часы и ожидание настоящие.
#[cfg(feature = "measure")]
#[expect(clippy::disallowed_methods)]
pub mod measure;

// Система сценариев - настоящие файлы, часы и потоки.
#[cfg(test)]
#[allow(clippy::disallowed_methods, clippy::disallowed_types)]
mod scenarios;

// Система: файлы, часы, процессы и потоки живут здесь.
#[expect(clippy::disallowed_methods, clippy::disallowed_types)]
pub mod system;
