//! Редактор: исполнитель, край и компоненты.

pub mod config;
pub mod disk;
pub mod exec;
pub mod file_ops;
pub mod guard;
pub mod hints;
pub mod layout;
mod list;
pub mod panes;
pub mod popup;
// Край сценариев - настоящие файлы, часы и потоки.
#[cfg(test)]
#[allow(clippy::disallowed_methods, clippy::disallowed_types)]
mod scenarios;
pub mod search;
pub mod servers;
pub mod texts;
pub mod widget;
pub mod world;
