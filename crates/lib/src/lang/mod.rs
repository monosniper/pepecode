//! Язык текста: описания языков (`languages`), грамматики и разбор tree-sitter (`grammars`, `syntax`), докблоки (`docblock`,
//! `docs`) и варианты дополнения (`completion`).

pub mod completion;
pub mod docblock;
pub mod docs;
pub mod grammars;
pub mod languages;
pub mod semantic_tokens;
pub mod syntax;
