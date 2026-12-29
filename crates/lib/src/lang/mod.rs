//! Язык текста: описания языков (`languages`), языки файла
//! и слои шаблонов (`language_chain`), правила "шаблон пути → язык" (`file_languages`), грамматики и разбор tree-sitter (`grammars`,
//! `syntax`), докблоки (`docblock`, `docs`) и варианты дополнения (`completion`).

pub mod completion;
pub mod docblock;
pub mod docs;
pub mod file_languages;
pub mod grammars;
pub mod language_chain;
pub mod languages;
pub mod semantic_tokens;
pub mod syntax;
