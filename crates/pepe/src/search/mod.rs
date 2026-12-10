//! Поиск: по проекту, нечёткий поиск по имени, строка ввода.

mod finder;
pub(crate) mod finders;
pub(crate) mod fuzzy;
pub(crate) mod project_search;
pub(crate) mod prompt;
mod state;

pub(crate) use state::Finder;
