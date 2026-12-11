//! Язык текста: разбор и подсветка (`parse`), замечания и проверки (`diag`), подсказки,
//! докблоки, дополнение и крошки (`hints`), переходы и иерархия (`nav`); грамматики и разбор
//! tree-sitter (`syntax`, `grammars`) - нейтральные.

pub(crate) mod diag;
pub(crate) mod grammars;
pub(crate) mod hints;
pub(crate) mod nav;
pub(crate) mod parse;
pub(crate) mod syntax;
