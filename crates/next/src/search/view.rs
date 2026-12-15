use crate::exec::{
    Key, One, Part,
    view::{AreaId, AreaRef},
};

/// Окошко предпросмотра.
pub const PREVIEW: AreaRef = AreaRef {
    part: Part::Search,
    area: AreaId::Preview,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Find,
    File,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PromptView {
    pub kind: Kind,
    pub text: String,
    /// Курсор и выделение поля, в символах.
    pub caret: Option<usize>,
    pub selection: Option<(usize, usize)>,
}

/// Открытая строка ввода.
pub struct Prompt;

impl Key for Prompt {
    type Pub = One<super::Search>;
    type Id = ();
    type Value = PromptView;
}
