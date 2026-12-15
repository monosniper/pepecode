//! Пилот устройства редактора: исполнитель, край и цепочка компонентов.

pub mod config;
pub mod disk;
pub mod exec;
pub mod follow;
pub mod guard;
pub mod hints;
pub mod layout;
pub mod panes;
pub mod popup;
#[cfg(test)]
mod scenarios;
pub mod search;
pub mod servers;
pub mod texts;
pub mod world;
