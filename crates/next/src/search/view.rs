use crate::exec::{Key, One};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Find,
    File,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PromptView {
    pub kind: Kind,
    pub text: String,
}

/// Открытая строка ввода.
pub struct Prompt;

impl Key for Prompt {
    type Pub = One<super::Search>;
    type Id = ();
    type Value = PromptView;
}
