//! Подсветка синтаксиса `pepe`: цвета кусков файлов через общий кэш и копии текстов вслед за
//! правками; разбор tree-sitter - `pepe_lib::lang::syntax`.

pub(crate) mod follow;
pub(crate) mod pieces;

pub(crate) use pepe_lib::lang::syntax::*;
