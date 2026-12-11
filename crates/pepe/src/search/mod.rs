//! Поиск: в файле, по проекту, нечёткий поиск по имени (компонент `Search`); строка ввода -
//! компонент `Prompt` (`prompt`).

pub(crate) mod files;
mod finder;
pub(crate) mod finders;
pub(crate) mod fuzzy;
pub(crate) mod msg;
pub(crate) mod project_search;
pub(crate) mod prompt;
mod state;

pub(crate) use state::Search;
