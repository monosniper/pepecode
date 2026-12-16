use std::sync::Arc;

use crate::{
    exec::{Key, One},
    world::Requirement,
};

/// Что из нужного редактору есть на машине; `None` - проверки ещё не было.
pub struct Environment;

impl Key for Environment {
    type Pub = One<super::Need>;
    type Id = ();
    type Value = Option<Arc<[Requirement]>>;
}
