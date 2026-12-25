//! Редактор: исполнитель, система и компоненты.

// Отсюда макрос `log!`.
#[macro_use]
extern crate pepe_lib;

pub mod changes;
pub mod claude_chats;
pub mod completion;
pub mod config;
pub mod diag;
mod diffs;
pub mod disk;
pub mod exec;
pub mod file_ops;
pub mod file_outline;
pub mod files;
mod formatting;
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
pub mod symbol_rename;
pub mod texts;
pub mod unsaved_changes;
pub mod updates;
pub mod vcs;
pub mod viewers;
pub mod widget;

// Замеры идут по настоящим часам и ждут настоящих работ.
#[cfg(feature = "measure")]
#[expect(clippy::disallowed_methods)]
pub mod measure;

// Сценарии работают с настоящими файлами, часами и потоками.
#[cfg(test)]
#[allow(clippy::disallowed_methods, clippy::disallowed_types)]
mod scenarios;

// Только здесь можно обращаться к файлам, часам, процессам и потокам напрямую.
#[expect(clippy::disallowed_methods, clippy::disallowed_types)]
pub mod system;
