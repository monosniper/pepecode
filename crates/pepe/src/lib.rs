//! Редактор: исполнитель, край и компоненты.

// Макрос `log!`.
#[macro_use]
extern crate pepe_lib;

pub mod completion;
pub mod config;
pub mod diag;
pub mod disk;
pub mod exec;
pub mod file_ops;
pub mod files;
pub mod guard;
pub mod hints;
pub mod history;
pub mod layout;
mod registry;
// Инструмент замеров: часы и ожидание настоящие.
#[cfg(feature = "measure")]
#[expect(clippy::disallowed_methods)]
pub mod measure;
pub mod nav;
pub mod need;
pub mod panes;
pub mod parse;
pub mod popup;
pub mod preview;
// Край сценариев - настоящие файлы, часы и потоки.
#[cfg(test)]
#[allow(clippy::disallowed_methods, clippy::disallowed_types)]
mod scenarios;
pub mod search;
pub mod servers;
pub mod session;
pub mod setup;
pub mod status;
pub mod talk;
pub mod texts;
pub mod vcs;
pub mod viewers;
pub mod widget;
// Край: файлы, часы, процессы и потоки живут здесь.
#[expect(clippy::disallowed_methods, clippy::disallowed_types)]
pub mod system;
