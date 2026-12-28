//! Поиск: нечёткий по именам (`fuzzy`), в тексте (`find`), файлов проекта (`files`) и строк во всём
//! проекте (`project_search`).

pub mod directories;
pub mod files;
pub mod find;
pub mod fuzzy;
pub mod project_search;
pub mod scope;
