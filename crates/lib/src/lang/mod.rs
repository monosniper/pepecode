//! Язык текста: грамматики и разбор tree-sitter (`grammars`, `syntax`), замечания своих
//! проверок (`diag`), докблоки и дополнение (`hints`).

pub mod diag;
pub mod grammars;
pub mod hints;
pub mod semantic_tokens;
pub mod syntax;
