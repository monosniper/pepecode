//! Язык текста: подсветка и грамматики, семантические токены, докблоки, дополнение, подсказки
//! (у слова, параметров, в коде), переходы по коду, замечания и свои проверки.

pub(crate) mod checks;
pub(crate) mod code_nav;
pub(crate) mod completion;
pub(crate) mod crumbs;
pub(crate) mod docblock;
pub(crate) mod docs;
pub(crate) mod facts;
pub(crate) mod fixes;
pub(crate) mod git_facts;
pub(crate) mod grammars;
pub(crate) mod hover;
pub(crate) mod inlays;
pub(crate) mod problems;
pub(crate) mod semantic_tokens;
pub(crate) mod signature;
mod state;
pub(crate) mod syntax;
pub(crate) mod text_analysis;

pub(crate) use state::{Lang, LangMsg};
