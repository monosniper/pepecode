use std::{path::PathBuf, sync::Arc};

use pepe_lib::lang::syntax::SyntaxTree;

use crate::exec::{SinglePublisher, ViewType};

/// Деревья последнего разбора текста; `None` - язык разбирается без них или разбор не удался.
#[derive(Clone, Debug)]
pub struct ParsedTreeView(pub Option<Arc<SyntaxTree>>);

/// Деревья сравниваются по указателю.
impl PartialEq for ParsedTreeView {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(tree), Some(other_tree)) => Arc::ptr_eq(tree, other_tree),
            (None, None) => true,
            _ => false,
        }
    }
}

/// Вид есть, когда текст разобран хоть раз.
pub struct ParsedTree;

impl ViewType for ParsedTree {
    type Publisher = SinglePublisher<super::Highlighting>;
    type Id = PathBuf;
    type Value = ParsedTreeView;
}
